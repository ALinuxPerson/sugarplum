//! Where the two sides find each other's files. Everything is under the host's
//! `/tmp`, which Darling reaches through [`DARLING_HOST_ROOT`].

use std::path::{Path, PathBuf};

use crate::{Pid, WindowId};

/// The WindowServer socket, as a host path.
pub const SOCKET_PATH: &str = "/tmp/aqua-windowserver.sock";

/// The host's root directory as seen from inside a Darling prefix.
pub const DARLING_HOST_ROOT: &str = "/Volumes/SystemRoot";

/// The shared memory file holding a window's pixels, as a host path.
pub fn backing_path(pid: Pid, wid: WindowId) -> PathBuf {
    PathBuf::from(format!("/tmp/aqua-win-{pid}-{wid}.shm"))
}

/// Return the host path as seen from inside a Darling prefix.
pub fn darling_host_path(path: &Path) -> PathBuf {
    let mut rooted = PathBuf::from(DARLING_HOST_ROOT);
    rooted.push(path.strip_prefix("/").unwrap_or(path));
    rooted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn darling_paths() {
        assert_eq!(
            darling_host_path(Path::new(SOCKET_PATH)),
            PathBuf::from("/Volumes/SystemRoot/tmp/aqua-windowserver.sock")
        );
        assert_eq!(
            darling_host_path(&backing_path(Pid(258), WindowId(100))),
            PathBuf::from("/Volumes/SystemRoot/tmp/aqua-win-258-100.shm")
        );
    }
}
