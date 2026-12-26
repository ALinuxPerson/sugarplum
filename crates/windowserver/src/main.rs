//! The Sugarplum window server: the client sockets, input devices and screen
//! around the state machine of [`sugarplum_windowserver_base`] and [`sugarplum_windowserver_mach`]. With a subcommand it is
//! one of the harness's [`tools`] instead.

#![allow(
    unsafe_code,
    reason = "mapping a client's pixel file and making Smithay's EGL display and renderer are unsafe calls"
)]

mod compositor;
mod cursor;
mod drm;
mod input;
mod ipc;
mod scene;
mod screenshot;
mod tools;
mod winit;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context;
use calloop::signals::{Signal, Signals};
use clap::{Parser, ValueEnum};
use directories::ProjectDirs;
use ipc::IpcServer;
use sugarplum_models::{DesktopSize, DisplayScale, env, paths};
use sugarplum_windowserver_base::Config;
use tools::Tool;

/// The longest layout name that is accepted.
const MAX_LAYOUT_LEN: usize = 23;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Backend {
    /// A window on the host Wayland compositor.
    Winit,
    /// Scanout through DRM/KMS on a VT of its own.
    Drm,
}

/// The Sugarplum window server.
#[derive(Debug, Parser)]
#[command(version, args_conflicts_with_subcommands = true)]
struct Args {
    /// Without a subcommand, the server is started.
    #[command(subcommand)]
    tool: Option<Tool>,
    /// Where apps connect.
    #[arg(long, default_value_os_t = paths::socket().into_path_buf())]
    socket: PathBuf,
    /// Desktop width in points.
    #[arg(long, default_value_t = 1280, value_parser = clap::value_parser!(u32).range(1..=i64::from(i32::MAX)))]
    width: u32,
    /// Desktop height in points.
    #[arg(long, default_value_t = 800, value_parser = clap::value_parser!(u32).range(1..=i64::from(i32::MAX)))]
    height: u32,
    /// Backing pixels per desktop point (1 or 2). Defaults to 2 on HiDPI outputs, else 1.
    #[arg(long, env = env::windowserver::SCALE, value_parser = clap::value_parser!(u32).range(1..=2))]
    scale: Option<u32>,
    /// Where the desktop is shown.
    #[arg(long, value_enum, default_value_t = Backend::Winit)]
    backend: Backend,
    /// Where screenshots are written [default: next to the log file].
    #[arg(long)]
    screenshot_dir: Option<PathBuf>,
    /// XKB layout, or `layout:variant`. Empty falls back to XKB_DEFAULT_LAYOUT, then `us`.
    #[arg(long, env = env::windowserver::KEYBOARD_LAYOUT)]
    keyboard_layout: Option<String>,
}

/// Where screenshots go by default: next to the active log file.
fn default_screenshot_dir(log_file: &Path) -> PathBuf {
    log_file
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// The session's layout: the first entry of `requested`, else of `xkb_default`, else `us`. It is only checked and
/// logged here: apps read theirs from HIToolbox's preferences.
fn keyboard_layout(requested: Option<&str>, xkb_default: Option<String>) -> anyhow::Result<String> {
    let first_entry = |value: &str| value.split(',').next().unwrap_or("").trim().to_string();

    let raw = requested
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
        .or(xkb_default);
    let layout = raw.map_or_else(|| "us".to_string(), |raw| first_entry(&raw));
    anyhow::ensure!(!layout.is_empty(), "keyboard layout has no first entry");
    anyhow::ensure!(
        layout.len() <= MAX_LAYOUT_LEN,
        "keyboard layout {layout:?} is longer than {MAX_LAYOUT_LEN} bytes"
    );
    Ok(layout)
}

fn main() -> anyhow::Result<ExitCode> {
    // The log file the subscriber appends to: `SUGARPLUM_WINDOWSERVER_LOG_FILE`, else
    // `windowserver.log` under the XDG state directory.
    fn log_file_path() -> PathBuf {
        let dirs = ProjectDirs::from("", "", "sugarplum");
        let state_dir = dirs.as_ref().and_then(ProjectDirs::state_dir);
        paths::windowserver_log(state_dir).into_path_buf()
    }

    let args = Args::parse();
    if let Some(tool) = args.tool {
        return Ok(tool.run());
    }
    // The DRM backend reads these signals from its event loop. Block them now,
    // before the log writer thread starts, so that it inherits the mask.
    let signals = match args.backend {
        Backend::Drm => Some(Signals::new(&[Signal::SIGTERM, Signal::SIGINT])?),
        Backend::Winit => None,
    };

    let log_file = log_file_path();
    let _log = sugarplum_logging::init(&log_file)?;

    let layout = keyboard_layout(args.keyboard_layout.as_deref(), env::xkb::default_layout())?;
    let screenshot_dir = args
        .screenshot_dir
        .unwrap_or_else(|| default_screenshot_dir(&log_file));
    // Apps create their window buffers here, possibly as another user.
    if let Err(error) = paths::create_runtime_dirs(paths::runtime_dir()) {
        tracing::warn!(%error, "could not create the runtime directory");
    }
    let ipc = IpcServer::bind(&args.socket)
        .with_context(|| format!("could not listen on {}", args.socket.display()))?;
    tracing::info!("keyboard layout {}", layout);
    let config = Config {
        desktop: DesktopSize::new(args.width, args.height),
        scale: DisplayScale::default(),
        // Only the DRM backend owns the keyboard, so only it has shortcuts.
        hotkeys: args.backend == Backend::Drm,
    };

    match signals {
        Some(signals) => drm::run(
            config,
            session_user(),
            args.scale,
            ipc,
            &screenshot_dir,
            signals,
        ),
        None => winit::run(config, session_user(), args.scale, ipc, &screenshot_dir),
    }?;
    Ok(ExitCode::SUCCESS)
}

/// The user the compositor runs as, from `/etc/passwd` (the real user, as `CopySessionClientDictionary` names it): its group
/// and login name, and the first comma-separated field of the comment (the full name). Empty names if the entry is missing.
fn session_user() -> sugarplum_mig::connection::SessionUser {
    use std::os::unix::fs::MetadataExt;
    let Ok(owner) = std::fs::metadata("/proc/self") else {
        return sugarplum_mig::connection::SessionUser::default();
    };
    let uid = owner.uid();
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    passwd
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(':').collect();
            (fields.len() >= 5 && fields[2].parse() == Ok(uid)).then(|| {
                sugarplum_mig::connection::SessionUser {
                    gid: fields[3].parse().unwrap_or(owner.gid()),
                    short_name: fields[0].to_owned(),
                    long_name: fields[4].split(',').next().unwrap_or_default().to_owned(),
                }
            })
        })
        .next()
        .unwrap_or(sugarplum_mig::connection::SessionUser {
            gid: owner.gid(),
            ..Default::default()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, clap::Error> {
        Args::try_parse_from(std::iter::once("sugarplum-windowserver").chain(args.iter().copied()))
    }

    #[test]
    fn defaults_to_winit() {
        let args = parse(&[]).unwrap();
        assert_eq!(args.backend, Backend::Winit);
        assert_eq!((args.width, args.height), (1280, 800));
        assert_eq!(args.scale, None);
        assert!(args.screenshot_dir.is_none());
        assert!(args.tool.is_none());
    }

    #[test]
    fn parses_drm_options() {
        let args = parse(&[
            "--backend",
            "drm",
            "--socket",
            "/tmp/x.sock",
            "--width",
            "640",
            "--scale",
            "2",
            "--screenshot-dir",
            "/tmp/shots",
        ])
        .unwrap();
        assert_eq!(args.backend, Backend::Drm);
        assert_eq!(args.socket, PathBuf::from("/tmp/x.sock"));
        assert_eq!(args.width, 640);
        assert_eq!(args.scale, Some(2));
        assert_eq!(args.screenshot_dir, Some(PathBuf::from("/tmp/shots")));
        assert_eq!(parse(&["--scale", "1"]).unwrap().scale, Some(1));
    }

    #[test]
    fn parses_the_tools() {
        for args in [
            &["screenshot", "/tmp/x.sock", "a.png"][..],
            &["screenshot", "/tmp/x.sock", "a.png", "--cursor", "--output"],
            &["screenshot", "/tmp/x.sock", "a.png", "--timeout", "2.5"],
        ] {
            let tool = parse(args).unwrap().tool;
            assert!(matches!(tool, Some(Tool::Screenshot { .. })), "{args:?}");
        }
        let args = ["window-list", "/tmp/x.sock", "w.json", "--timeout", "15"];
        let tool = parse(&args).unwrap().tool;
        assert!(matches!(tool, Some(Tool::WindowList { .. })));
    }

    #[test]
    fn rejects_unknown_and_malformed_arguments() {
        for args in [
            &["--backend", "x11"][..],
            &["--backend"],
            &["--fullscreen"],
            &["extra"],
            &["--width", "wide"],
            &["--width", "0"],
            &["--height", "4294967295"],
            &["--scale", "0"],
            &["--scale", "3"],
            &["--scale", "two"],
            &["--socket"],
            &["screenshot", "/tmp/x.sock"],
            &["window-list", "/tmp/x.sock", "w.json", "--cursor"],
            &["window-list", "/tmp/x.sock", "w.json", "--timeout", "-1"],
            &["--scale", "2", "window-list", "/tmp/x.sock", "w.json"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn picks_the_first_keyboard_layout() {
        let xkb = || Some("de:nodeadkeys".to_string());
        assert_eq!(keyboard_layout(None, None).unwrap(), "us");
        assert_eq!(keyboard_layout(Some("fr, de"), xkb()).unwrap(), "fr");
        assert_eq!(keyboard_layout(Some(" "), xkb()).unwrap(), "de:nodeadkeys");
        assert_eq!(
            keyboard_layout(None, Some("de,us".to_string())).unwrap(),
            "de"
        );
        assert!(keyboard_layout(Some(",de"), None).is_err());
        assert!(keyboard_layout(Some(&"x".repeat(24)), None).is_err());
    }

    #[test]
    fn screenshots_default_next_to_the_log() {
        assert_eq!(
            default_screenshot_dir(Path::new("/run/logs/windowserver.log")),
            PathBuf::from("/run/logs")
        );
    }
}
