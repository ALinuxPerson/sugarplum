//! Mach semaphores, which travel between tasks as send rights.

use std::mem::ManuallyDrop;
use std::time::Duration;

use mach2::clock_types::mach_timespec_t;
use mach2::semaphore::{
    semaphore_create, semaphore_destroy, semaphore_signal, semaphore_timedwait,
};
use mach2::sync_policy::SYNC_POLICY_FIFO;
use sugarplum_models::PortName;

use super::{MachError, SendRight, check, task};

/// Signal the semaphore that `right` names, waking one thread that waits on it, or the next one to wait. Never blocks.
/// The right may come from another task: a client sends its semaphore to a server to be told that something is done.
///
/// # Errors
///
/// Returns the kernel's error. [`MachError::is_dead_semaphore`] says the semaphore is gone; a right to a port that is no
/// semaphore is another error and sends that port nothing.
pub fn signal_semaphore(right: &SendRight) -> Result<(), MachError> {
    // SAFETY: plain name of a right this task holds as long as `right` lives; the kernel checks that it is a semaphore.
    let code = unsafe { semaphore_signal(right.name().0) };
    check("semaphore_signal", code)
}

/// A semaphore this task made. Dropping it destroys the semaphore, and rights to it elsewhere go dead. The relay only
/// signals other tasks' semaphores; this is for tests that play the client.
#[derive(Debug)]
pub struct Semaphore {
    right: ManuallyDrop<SendRight>,
}

impl Semaphore {
    /// A new semaphore with a count of zero.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error if the semaphore cannot be made.
    pub fn new() -> Result<Self, MachError> {
        let mut name = 0;
        // SAFETY: `name` is a valid out pointer and the task port is this task's own.
        let code = unsafe { semaphore_create(task(), &mut name, SYNC_POLICY_FIFO, 0) };
        check("semaphore_create", code)?;
        Ok(Self {
            right: ManuallyDrop::new(SendRight::adopt(PortName(name))),
        })
    }

    /// The right to send to whoever is to signal this semaphore.
    #[must_use]
    pub fn right(&self) -> &SendRight {
        &self.right
    }

    /// Wait for a signal, at most `timeout`.
    ///
    /// # Errors
    ///
    /// Returns [`MachError::TimedOut`] if no signal came, or the kernel's error.
    pub fn wait(&self, timeout: Duration) -> Result<(), MachError> {
        let timeout = mach_timespec_t {
            tv_sec: u32::try_from(timeout.as_secs()).unwrap_or(u32::MAX),
            tv_nsec: timeout.subsec_nanos().cast_signed(),
        };
        // SAFETY: plain name of the semaphore this value owns, and a timeout passed by value.
        let code = unsafe { semaphore_timedwait(self.right.name().0, timeout) };
        if code == mach2::kern_return::KERN_OPERATION_TIMED_OUT {
            return Err(MachError::TimedOut);
        }
        check("semaphore_timedwait", code)
    }
}

impl Drop for Semaphore {
    fn drop(&mut self) {
        // SAFETY: plain name of the semaphore this value owns. The call moves the one reference this value holds to the
        // kernel, which is why the right is not dropped as well.
        let _ = unsafe { semaphore_destroy(task(), self.right.name().0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mach::{ReceiveRight, exclusive};

    #[test]
    fn a_signal_through_a_second_right_wakes_the_wait_once() {
        let _serial = exclusive();
        let semaphore = Semaphore::new().unwrap();
        let short = Duration::from_millis(10);
        assert_eq!(semaphore.wait(short), Err(MachError::TimedOut));
        let sent = semaphore.right().clone_right().unwrap();
        signal_semaphore(&sent).unwrap();
        semaphore.wait(Duration::from_secs(1)).unwrap();
        assert_eq!(semaphore.wait(short), Err(MachError::TimedOut));
    }

    #[test]
    fn a_destroyed_semaphore_is_dead_and_another_port_is_not_a_semaphore() {
        let _serial = exclusive();
        let semaphore = Semaphore::new().unwrap();
        let sent = semaphore.right().clone_right().unwrap();
        drop(semaphore);
        let error = signal_semaphore(&sent).unwrap_err();
        assert!(error.is_dead_semaphore(), "{error}");

        let port = ReceiveRight::allocate().unwrap();
        let error = signal_semaphore(&port.make_send().unwrap()).unwrap_err();
        assert!(!error.is_dead_semaphore(), "{error}");
        assert_eq!(crate::mach::receive_id(port.name()), None);
        let dead = port.make_send().unwrap();
        drop(port);
        assert!(signal_semaphore(&dead).unwrap_err().is_dead_semaphore());
    }
}
