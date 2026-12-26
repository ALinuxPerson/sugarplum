//! Which process is at the other end of a client's socket.

use std::fs;
use std::os::unix::net::UnixStream;

use sugarplum_models::Pid;

/// The pid that the process which opened the socket has for itself. For a process in Darling that is its Darwin pid: Darling
/// runs it in a pid namespace of its own. `None`, with a line in the log, if the process is gone or can't be looked up.
///
/// The kernel notes the process when it connects, so another one that is given the socket doesn't count.
pub fn pid(stream: &UnixStream) -> Option<Pid> {
    let host = match rustix::net::sockopt::socket_peercred(stream) {
        Ok(credentials) => credentials.pid,
        Err(error) => {
            tracing::warn!(%error, "a client's process is unknown");
            return None;
        }
    };
    let host = host.as_raw_nonzero();
    let status = match fs::read(format!("/proc/{host}/status")) {
        Ok(status) => status,
        Err(error) => {
            tracing::warn!(host, %error, "a client's process is unknown");
            return None;
        }
    };
    let pid = innermost_pid(&String::from_utf8_lossy(&status));
    if pid.is_none() {
        tracing::warn!(host, "a client's process has no pid in its status");
    }
    pid
}

/// The pid of a process in the innermost pid namespace that it is in: the last number of `NSpid:` in its
/// `/proc/<pid>/status`, which lists its pids from the reader's namespace inwards.
fn innermost_pid(status: &str) -> Option<Pid> {
    let pids = status
        .lines()
        .find_map(|line| line.strip_prefix("NSpid:"))?;
    pids.split_whitespace().last()?.parse().ok().map(Pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_innermost_pid_is_the_last_of_the_line() {
        let status = |line| format!("Name:\tmldr\nPid:\t4211\n{line}NStgid:\t4211\t57\t9\n");
        let pid = |line| innermost_pid(&status(line));
        assert_eq!(pid("NSpid:\t4211\n"), Some(Pid(4211)));
        assert_eq!(pid("NSpid:\t4211\t57\n"), Some(Pid(57)));
        assert_eq!(pid("NSpid:\t4211\t57\t8\n"), Some(Pid(8)));
        for unknown in ["", "NSpid:\n", "NSpid:\t4211\tx\n", "NSpid:\t4211\t-1\n"] {
            assert_eq!(pid(unknown), None, "{unknown:?}");
        }
        assert_eq!(innermost_pid(""), None);
    }

    #[test]
    fn the_process_that_opened_a_socket_is_found_with_its_own_pid() {
        let (stream, _other) = UnixStream::pair().unwrap();
        assert_eq!(pid(&stream), Some(Pid(std::process::id())));
    }
}
