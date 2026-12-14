mod cursor;
mod drm;
mod input;
mod ipc;
mod scene;
mod screenshot;
mod space;
mod winit;

use std::env;
use std::path::{Path, PathBuf};

use ipc::IpcServer;
use sugarplum_models::paths::SOCKET_PATH;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    Winit,
    Drm,
}

struct Args {
    socket: PathBuf,
    width: u32,
    height: u32,
    backend: Backend,
    screenshot_dir: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    parse_arg_list(env::args().skip(1))
}

fn parse_arg_list(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut socket = PathBuf::from(SOCKET_PATH);
    let mut width = 1280u32;
    let mut height = 800u32;
    let mut backend = Backend::Winit;
    let mut screenshot_dir = None;

    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--socket" => {
                if let Some(v) = args.next() {
                    socket = PathBuf::from(v);
                }
            }
            "--width" => {
                if let Some(v) = args.next() {
                    width = v.parse().unwrap_or(width);
                }
            }
            "--height" => {
                if let Some(v) = args.next() {
                    height = v.parse().unwrap_or(height);
                }
            }
            "--backend" => {
                backend = match args.next().as_deref() {
                    Some("winit") => Backend::Winit,
                    Some("drm") => Backend::Drm,
                    other => return Err(format!("unknown --backend {other:?} (winit or drm)")),
                };
            }
            "--screenshot-dir" => {
                screenshot_dir = args.next().map(PathBuf::from);
            }
            _ => {}
        }
    }
    Ok(Args {
        socket,
        width,
        height,
        backend,
        screenshot_dir,
    })
}

const LOG_FILE_VAR: &str = "A4D_WINDOWSERVER_LOG_FILE";

/// The log file the subscriber appends to: `A4D_WINDOWSERVER_LOG_FILE`, else the default.
fn log_file_path() -> PathBuf {
    env::var_os(LOG_FILE_VAR)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_log_file)
}

fn default_log_file() -> PathBuf {
    env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join("aqua4darling-work/logs/windowserver.log"))
        .unwrap_or_else(|| env::temp_dir().join("aqua4darling-windowserver.log"))
}

/// Where screenshots go by default: next to the active log file.
fn default_screenshot_dir(log_file: &Path) -> PathBuf {
    log_file
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map_or_else(
            || {
                env::var_os("HOME")
                    .map(|home| PathBuf::from(home).join("aqua4darling-work/logs"))
                    .unwrap_or_else(env::temp_dir)
            },
            Path::to_path_buf,
        )
}

fn keyboard_layout_from_env() -> String {
    let non_empty = |name: &str| env::var(name).ok().filter(|v| !v.trim().is_empty());
    let raw = non_empty("A4D_WINDOWSERVER_KEYBOARD_LAYOUT").or_else(|| {
        non_empty("XKB_DEFAULT_LAYOUT").map(|layout| match non_empty("XKB_DEFAULT_VARIANT") {
            Some(variant) => format!("{}:{}", first_entry(&layout), first_entry(&variant)),
            None => layout,
        })
    });
    let first = raw
        .as_deref()
        .map(first_entry)
        .filter(|v| !v.is_empty())
        .unwrap_or("us");
    let mut end = first.len().min(23);
    while !first.is_char_boundary(end) {
        end -= 1;
    }
    first[..end].to_string()
}

fn first_entry(value: &str) -> &str {
    value.split(',').next().unwrap_or("").trim()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    a4d_logging::init(LOG_FILE_VAR, &[default_log_file()])?;

    let args = parse_args()?;
    let screenshot_dir = args
        .screenshot_dir
        .unwrap_or_else(|| default_screenshot_dir(&log_file_path()));
    let mut ipc = IpcServer::bind(&args.socket, args.width, args.height)?;
    let keyboard_layout = keyboard_layout_from_env();
    tracing::info!("keyboard layout {}", keyboard_layout);
    ipc.set_keyboard_layout(keyboard_layout);

    match args.backend {
        Backend::Winit => winit::run(ipc, args.width, args.height, &screenshot_dir),
        Backend::Drm => drm::run(ipc, args.width, args.height, &screenshot_dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        parse_arg_list(args.iter().map(|arg| arg.to_string()))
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
    fn rejects_unknown_backends() {
        assert!(parse(&["--backend", "x11"]).is_err());
        assert!(parse(&["--backend"]).is_err());
    }

    #[test]
    fn screenshots_default_next_to_the_log() {
        assert_eq!(
            default_screenshot_dir(Path::new("/run/logs/windowserver.log")),
            PathBuf::from("/run/logs")
        );
    }
}
