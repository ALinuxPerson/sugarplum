//! Every runtime path, and how the two sides of the Darling chroot name it.
//!
//! Shared files live under `/tmp/sugarplum` on the host, which Darling reaches
//! through [`DARLING_HOST_ROOT`]. Environment overrides are read through
//! [`crate::env`].

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::{Pid, WindowId, env as vars};

/// The host's root directory as seen from inside a Darling prefix.
pub const DARLING_HOST_ROOT: &str = "/Volumes/SystemRoot";

const RUNTIME_DIR: &str = "/tmp/sugarplum";
const SURFACES: &str = "surfaces";
const DUMPS: &str = "dumps";
const LOGS: &str = "logs";

/// A path as Linux names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostPath(PathBuf);

/// A path as a process inside a Darling prefix names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DarlingPath(PathBuf);

impl HostPath {
    /// A path on the host, as given: a test's temporary file, or an override.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// The same file as seen from inside a Darling prefix.
    #[must_use]
    pub fn to_darling(&self) -> DarlingPath {
        let mut rooted = PathBuf::from(DARLING_HOST_ROOT);
        rooted.push(self.0.strip_prefix("/").unwrap_or(&self.0));
        DarlingPath(rooted)
    }

    /// Give up the type and return the plain path.
    #[must_use]
    pub fn into_path_buf(self) -> PathBuf {
        self.0
    }
}

impl DarlingPath {
    /// A path as a process inside Darling names it, as given: an override, or a test's temporary file.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// Give up the type and return the plain path.
    #[must_use]
    pub fn into_path_buf(self) -> PathBuf {
        self.0
    }
}

impl AsRef<Path> for HostPath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for DarlingPath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

/// The directory holding everything the two sides share.
#[must_use]
pub fn runtime_dir() -> HostPath {
    HostPath(PathBuf::from(RUNTIME_DIR))
}

fn in_runtime_dir(dir: &str, name: String) -> HostPath {
    HostPath(runtime_dir().0.join(dir).join(name))
}

/// The WindowServer socket.
#[must_use]
pub fn socket() -> HostPath {
    HostPath(runtime_dir().0.join("windowserver.sock"))
}

/// The shared memory file holding a window's pixels.
#[must_use]
pub fn backing(pid: Pid, wid: WindowId) -> HostPath {
    in_runtime_dir(SURFACES, format!("{pid}-{wid}.shm"))
}

/// The debug dump of a window's pixels.
#[must_use]
pub fn dump(wid: WindowId) -> HostPath {
    in_runtime_dir(DUMPS, format!("{wid}.bgra"))
}

/// The socket SkyLight connects to: `SUGARPLUM_SKYLIGHT_WINDOWSERVER_SOCK`, else [`socket`].
#[must_use]
pub fn skylight_socket() -> DarlingPath {
    vars::skylight::windowserver_sock().map_or_else(|| socket().to_darling(), DarlingPath)
}

/// SkyLight's log file: `SUGARPLUM_SKYLIGHT_LOG_FILE`, else one per process.
#[must_use]
pub fn skylight_log(pid: Pid) -> DarlingPath {
    vars::skylight::log_file().map_or_else(
        || in_runtime_dir(LOGS, format!("skylight-{pid}.log")).to_darling(),
        DarlingPath,
    )
}

/// The socket the layer readback library presents on: `SUGARPLUM_LAYER_READBACK_SOCKET`, else [`socket`] as Darling names it.
#[must_use]
pub fn layer_readback_socket() -> DarlingPath {
    vars::layer_readback::socket().map_or_else(|| socket().to_darling(), DarlingPath)
}

/// The layer readback library's log file: `SUGARPLUM_LAYER_READBACK_LOG_FILE`, else one per process.
#[must_use]
pub fn layer_readback_log(pid: Pid) -> DarlingPath {
    vars::layer_readback::log_file().map_or_else(
        || in_runtime_dir(LOGS, format!("layer-readback-{pid}.log")).to_darling(),
        DarlingPath,
    )
}

/// The socket the Mach relay connects to: `SUGARPLUM_MACH_RELAY_SOCKET`, else [`socket`] as Darling names it.
#[must_use]
pub fn relay_socket() -> DarlingPath {
    vars::mach_relay::socket().map_or_else(|| socket().to_darling(), DarlingPath)
}

/// The Mach relay's log file: `SUGARPLUM_MACH_RELAY_LOG_FILE`, else `logs/mach-relay.log` in the runtime
/// directory as Darling names it.
#[must_use]
pub fn relay_log() -> DarlingPath {
    vars::mach_relay::log_file().map_or_else(
        || in_runtime_dir(LOGS, "mach-relay.log".into()).to_darling(),
        DarlingPath,
    )
}

/// WindowServer's log file: `SUGARPLUM_WINDOWSERVER_LOG_FILE`, else `windowserver.log`
/// in `state_dir`, else in the runtime directory when there is no state directory.
#[must_use]
pub fn windowserver_log(state_dir: Option<&Path>) -> HostPath {
    const NAME: &str = "windowserver.log";
    vars::windowserver::log_file().map_or_else(
        || {
            state_dir.map_or_else(
                || in_runtime_dir(LOGS, NAME.into()),
                |dir| HostPath(dir.join(NAME)),
            )
        },
        HostPath,
    )
}

/// Create the runtime directory and its subdirectories under `root`, which is
/// [`runtime_dir`] as the caller sees it. They are world-writable and sticky,
/// because the compositor and the apps may run as different users.
///
/// # Errors
///
/// Returns an error if a directory is missing and cannot be created, or if this
/// process created it and cannot set its mode.
pub fn create_runtime_dirs(root: impl AsRef<Path>) -> io::Result<()> {
    let root = root.as_ref();
    let subdirs = [SURFACES, DUMPS, LOGS].map(|name| root.join(name));
    for dir in std::iter::once(root).chain(subdirs.iter().map(PathBuf::as_path)) {
        let created = match fs::create_dir(dir) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
            Err(error) => return Err(error),
        };
        // The umask masks the mode at creation, so set it afterwards. Another
        // user's existing directory cannot be changed, and need not be.
        match fs::set_permissions(dir, fs::Permissions::from_mode(0o1777)) {
            Err(error) if created => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn darling_paths() {
        assert_eq!(
            socket().to_darling().as_ref(),
            Path::new("/Volumes/SystemRoot/tmp/sugarplum/windowserver.sock")
        );
        assert_eq!(
            backing(Pid(258), WindowId(100)).to_darling().as_ref(),
            Path::new("/Volumes/SystemRoot/tmp/sugarplum/surfaces/258-100.shm")
        );
        assert_eq!(
            dump(WindowId(100)).as_ref(),
            Path::new("/tmp/sugarplum/dumps/100.bgra")
        );
    }

    #[test]
    fn skylight_defaults() {
        vars::with_vars(&[], || {
            assert_eq!(skylight_socket(), socket().to_darling());
            assert_eq!(
                skylight_log(Pid(258)).as_ref(),
                Path::new("/Volumes/SystemRoot/tmp/sugarplum/logs/skylight-258.log")
            );
        });
    }

    #[test]
    fn relay_defaults_and_overrides() {
        vars::with_vars(&[], || {
            assert_eq!(relay_socket(), socket().to_darling());
            assert_eq!(
                relay_log().as_ref(),
                Path::new("/Volumes/SystemRoot/tmp/sugarplum/logs/mach-relay.log")
            );
        });
        let set = [
            (vars::mach_relay::SOCKET, "/x/s"),
            (vars::mach_relay::LOG_FILE, "/x/l"),
        ];
        vars::with_vars(&set, || {
            assert_eq!(relay_socket().as_ref(), Path::new("/x/s"));
            assert_eq!(relay_log().as_ref(), Path::new("/x/l"));
        });
    }

    #[test]
    fn overrides_win_unless_empty() {
        let set = [
            (vars::skylight::WINDOWSERVER_SOCK, "/x/y"),
            (vars::skylight::LOG_FILE, "/x/y"),
            (vars::windowserver::LOG_FILE, "/x/y"),
        ];
        vars::with_vars(&set, || {
            assert_eq!(skylight_socket().as_ref(), Path::new("/x/y"));
            assert_eq!(skylight_log(Pid(1)).as_ref(), Path::new("/x/y"));
            assert_eq!(windowserver_log(None).as_ref(), Path::new("/x/y"));
        });
        vars::with_vars(&[(vars::skylight::WINDOWSERVER_SOCK, "")], || {
            assert_eq!(skylight_socket(), socket().to_darling());
        });
    }

    #[test]
    fn windowserver_log_uses_the_state_dir() {
        vars::with_vars(&[], || {
            assert_eq!(
                windowserver_log(Some(Path::new("/state/sugarplum"))).as_ref(),
                Path::new("/state/sugarplum/windowserver.log")
            );
            assert_eq!(
                windowserver_log(None).as_ref(),
                Path::new("/tmp/sugarplum/logs/windowserver.log")
            );
        });
    }

    #[test]
    fn runtime_dirs_are_shared_and_sticky() {
        let root = std::env::temp_dir().join(format!("sugarplum-paths-{}", std::process::id()));
        create_runtime_dirs(&root).unwrap();
        create_runtime_dirs(&root).unwrap();
        for dir in [root.clone(), root.join("surfaces"), root.join("logs")] {
            let mode = fs::metadata(dir).unwrap().permissions().mode();
            assert_eq!(mode & 0o7777, 0o1777);
        }
        fs::remove_dir_all(root).unwrap();
    }
}
