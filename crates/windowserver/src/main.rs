//! The aqua4darling window server: the client sockets, input devices and screen
//! around [`sugarplum_windowserver_base`]'s state machine.

#![allow(unsafe_code)]
#![warn(
    missing_docs,
    unsafe_op_in_unsafe_fn,
    rustdoc::broken_intra_doc_links,
    clippy::missing_const_for_fn,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::missing_safety_doc,
    clippy::mod_module_files,
    clippy::multiple_unsafe_ops_per_block,
    clippy::undocumented_unsafe_blocks
)]

mod compositor;
mod cursor;
mod drm;
mod input;
mod ipc;
mod scene;
mod screenshot;
mod winit;

use std::env;
use std::path::{Path, PathBuf};

use anyhow::Context;
use calloop::signals::{Signal, Signals};
use clap::{Parser, ValueEnum};
use compositor::{Compositor, Mappings};
use directories::ProjectDirs;
use ipc::IpcServer;
use sugarplum_models::{DesktopSize, paths};
use sugarplum_windowserver_base::{Config, WindowServer};

/// The longest layout name the wire format carries.
const MAX_LAYOUT_LEN: usize = 23;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Backend {
    /// A window on the host Wayland compositor.
    Winit,
    /// Scanout through DRM/KMS on a VT of its own.
    Drm,
}

/// The aqua4darling window server.
#[derive(Debug, Parser)]
#[command(version)]
struct Args {
    /// Where apps connect.
    #[arg(long, default_value_os_t = paths::socket().into_path_buf())]
    socket: PathBuf,
    /// Desktop width in points.
    #[arg(long, default_value_t = 1280, value_parser = clap::value_parser!(u32).range(1..=i64::from(i32::MAX)))]
    width: u32,
    /// Desktop height in points.
    #[arg(long, default_value_t = 800, value_parser = clap::value_parser!(u32).range(1..=i64::from(i32::MAX)))]
    height: u32,
    /// Where the desktop is shown.
    #[arg(long, value_enum, default_value_t = Backend::Winit)]
    backend: Backend,
    /// Where screenshots are written [default: next to the log file].
    #[arg(long)]
    screenshot_dir: Option<PathBuf>,
    /// XKB layout, or `layout:variant`. Empty falls back to XKB_DEFAULT_LAYOUT, then `us`.
    #[arg(long, env = "A4D_WINDOWSERVER_KEYBOARD_LAYOUT")]
    keyboard_layout: Option<String>,
}

/// The log file the subscriber appends to: `A4D_WINDOWSERVER_LOG_FILE`, else
/// `windowserver.log` under the XDG state directory.
fn log_file_path() -> PathBuf {
    let dirs = ProjectDirs::from("", "", "sugarplum");
    let state_dir = dirs.as_ref().and_then(ProjectDirs::state_dir);
    paths::windowserver_log(|name| env::var_os(name), state_dir).into_path_buf()
}

/// Where screenshots go by default: next to the active log file.
fn default_screenshot_dir(log_file: &Path) -> PathBuf {
    log_file
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// The layout announced to apps: the first entry of `requested`, else of the
/// XKB defaults in `env`, else `us`.
fn keyboard_layout(
    requested: Option<&str>,
    env: impl Fn(&str) -> Option<String>,
) -> anyhow::Result<String> {
    let first_entry = |value: &str| value.split(',').next().unwrap_or("").trim().to_string();
    let non_empty = |value: Option<String>| value.filter(|v| !v.trim().is_empty());

    let raw = non_empty(requested.map(str::to_string)).or_else(|| {
        non_empty(env("XKB_DEFAULT_LAYOUT")).map(|layout| {
            match non_empty(env("XKB_DEFAULT_VARIANT")) {
                Some(variant) => format!("{}:{}", first_entry(&layout), first_entry(&variant)),
                None => layout,
            }
        })
    });
    let layout = raw.map_or_else(|| "us".to_string(), |raw| first_entry(&raw));
    anyhow::ensure!(!layout.is_empty(), "keyboard layout has no first entry");
    anyhow::ensure!(
        layout.len() <= MAX_LAYOUT_LEN,
        "keyboard layout {layout:?} is longer than {MAX_LAYOUT_LEN} bytes"
    );
    Ok(layout)
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    // The DRM backend reads these signals from its event loop. Block them now,
    // before the log writer thread starts, so that it inherits the mask.
    let signals = match args.backend {
        Backend::Drm => Some(Signals::new(&[Signal::SIGTERM, Signal::SIGINT])?),
        Backend::Winit => None,
    };

    let log_file = log_file_path();
    let _log = a4d_logging::init(&log_file)?;

    let layout = keyboard_layout(args.keyboard_layout.as_deref(), |name| env::var(name).ok())?;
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
        keyboard_layout: layout,
        // Only the DRM backend owns the keyboard, so only it has shortcuts.
        hotkeys: args.backend == Backend::Drm,
    };
    let server = WindowServer::new(config, Mappings::default());
    let compositor = Compositor::new(server, ipc);

    match signals {
        Some(signals) => drm::run(compositor, &screenshot_dir, signals),
        None => winit::run(compositor, &screenshot_dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, clap::Error> {
        Args::try_parse_from(std::iter::once("a4d-windowserver").chain(args.iter().copied()))
    }

    #[test]
    fn defaults_to_winit() {
        let args = parse(&[]).unwrap();
        assert_eq!(args.backend, Backend::Winit);
        assert_eq!((args.width, args.height), (1280, 800));
        assert!(args.screenshot_dir.is_none());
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
            "--screenshot-dir",
            "/tmp/shots",
        ])
        .unwrap();
        assert_eq!(args.backend, Backend::Drm);
        assert_eq!(args.socket, PathBuf::from("/tmp/x.sock"));
        assert_eq!(args.width, 640);
        assert_eq!(args.screenshot_dir, Some(PathBuf::from("/tmp/shots")));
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
            &["--socket"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn picks_the_first_keyboard_layout() {
        let xkb = |name: &str| match name {
            "XKB_DEFAULT_LAYOUT" => Some("de,us".to_string()),
            "XKB_DEFAULT_VARIANT" => Some("nodeadkeys,".to_string()),
            _ => None,
        };
        let unset = |_: &str| None;
        assert_eq!(keyboard_layout(None, unset).unwrap(), "us");
        assert_eq!(keyboard_layout(Some("fr, de"), xkb).unwrap(), "fr");
        assert_eq!(keyboard_layout(Some(" "), xkb).unwrap(), "de:nodeadkeys");
        assert!(keyboard_layout(Some(",de"), unset).is_err());
        assert!(keyboard_layout(Some(&"x".repeat(24)), unset).is_err());
    }

    #[test]
    fn screenshots_default_next_to_the_log() {
        assert_eq!(
            default_screenshot_dir(Path::new("/run/logs/windowserver.log")),
            PathBuf::from("/run/logs")
        );
    }
}
