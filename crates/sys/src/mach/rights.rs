//! Port rights as owned values.

use std::ffi::CString;
use std::mem::ManuallyDrop;

use mach2::bootstrap::{bootstrap_check_in, bootstrap_look_up, bootstrap_port, bootstrap_register};
use mach2::mach_port::{
    mach_port_allocate, mach_port_deallocate, mach_port_insert_right, mach_port_mod_refs,
    mach_port_request_notification,
};
use mach2::message::MACH_MSG_TYPE_MAKE_SEND;
use mach2::message::MACH_MSG_TYPE_MAKE_SEND_ONCE;
use mach2::port::{
    MACH_PORT_RIGHT_PORT_SET, MACH_PORT_RIGHT_RECEIVE, MACH_PORT_RIGHT_SEND, mach_port_t,
};
use sugarplum_models::PortName;

use super::{MachError, NOTIFY_DEAD_NAME, NOTIFY_NO_SENDERS, check, task};

unsafe extern "C" {
    fn mach_port_move_member(
        task: mach_port_t,
        member: mach_port_t,
        after: mach_port_t,
    ) -> mach2::kern_return::kern_return_t;
}

fn release(name: PortName) {
    // SAFETY: plain name; the caller owns one user reference of a send, send-once or dead-name right under it, which is
    // the one reference this gives up.
    let _ = unsafe { mach_port_deallocate(task(), name.0) };
}

/// One user reference of a send right (or of the dead name it became). Dropping it releases that reference; it is
/// not `Clone`, because a copy would be a second owner of the same reference ([`SendRight::clone_right`] makes a
/// second reference instead).
#[derive(Debug)]
pub struct SendRight {
    name: PortName,
}

impl SendRight {
    /// Adopt a send right the kernel just gave this task, under `name`, which this value now owns.
    pub(super) const fn adopt(name: PortName) -> Self {
        Self { name }
    }

    /// Own the send right under `name`.
    ///
    /// # Safety
    ///
    /// The task must hold a user reference of a send right (or dead name) under `name` that nothing else will
    /// release: this value gives it up when dropped.
    #[must_use]
    pub const unsafe fn from_raw(name: PortName) -> Self {
        Self { name }
    }

    /// The right's name in this task. The name is valid as long as this value lives.
    #[must_use]
    pub const fn name(&self) -> PortName {
        self.name
    }

    /// Give up ownership without releasing: the caller now holds the reference by its name.
    #[must_use]
    pub fn into_raw(self) -> PortName {
        let this = ManuallyDrop::new(self);
        this.name
    }

    /// A second user reference of the same right, for the relay to keep one and send the other.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error if the right cannot be referenced again.
    pub fn clone_right(&self) -> Result<Self, MachError> {
        // SAFETY: plain name; the kernel adds a reference to the send right this value owns.
        let code = unsafe { mach_port_mod_refs(task(), self.name.0, MACH_PORT_RIGHT_SEND, 1) };
        check("mach_port_mod_refs(send)", code)?;
        Ok(Self { name: self.name })
    }
}

impl Drop for SendRight {
    fn drop(&mut self) {
        release(self.name);
    }
}

/// One user reference of a send-once right. Dropped unused, the kernel sends the port's receiver a send-once
/// notification, which a MIG client waiting on its reply port takes as an error reply.
#[derive(Debug)]
pub struct SendOnceRight {
    name: PortName,
}

impl SendOnceRight {
    pub(super) const fn adopt(name: PortName) -> Self {
        Self { name }
    }

    /// Own the send-once right under `name`.
    ///
    /// # Safety
    ///
    /// The task must hold a send-once right under `name` that nothing else will release.
    #[must_use]
    pub const unsafe fn from_raw(name: PortName) -> Self {
        Self { name }
    }

    /// The right's name in this task.
    #[must_use]
    pub const fn name(&self) -> PortName {
        self.name
    }

    /// Give up ownership without releasing.
    #[must_use]
    pub fn into_raw(self) -> PortName {
        let this = ManuallyDrop::new(self);
        this.name
    }
}

impl Drop for SendOnceRight {
    fn drop(&mut self) {
        release(self.name);
    }
}

/// A receive right. Dropping it destroys the port: queued messages are destroyed and send rights elsewhere become
/// dead names. Send rights this task holds under the same name are separate [`SendRight`]s.
#[derive(Debug)]
pub struct ReceiveRight {
    name: PortName,
}

impl ReceiveRight {
    pub(super) const fn adopt(name: PortName) -> Self {
        Self { name }
    }

    /// Own the receive right under `name`.
    ///
    /// # Safety
    ///
    /// The task must hold the receive right under `name` and nothing else will release it.
    #[must_use]
    pub const unsafe fn from_raw(name: PortName) -> Self {
        Self { name }
    }

    /// Allocate a receive right.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error if the port cannot be allocated.
    pub fn allocate() -> Result<Self, MachError> {
        let mut name = 0;
        // SAFETY: `name` is a valid out pointer and the task port is this task's own.
        let code = unsafe { mach_port_allocate(task(), MACH_PORT_RIGHT_RECEIVE, &mut name) };
        check("mach_port_allocate", code).map(|()| Self {
            name: PortName(name),
        })
    }

    /// The right's name in this task.
    #[must_use]
    pub const fn name(&self) -> PortName {
        self.name
    }

    /// Give up ownership without releasing.
    #[must_use]
    pub fn into_raw(self) -> PortName {
        let this = ManuallyDrop::new(self);
        this.name
    }

    /// A new send right to this port, under this port's own name.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error if the right cannot be made.
    pub fn make_send(&self) -> Result<SendRight, MachError> {
        // SAFETY: plain names; the receive right this value owns is the port a send right is made to.
        let code = unsafe {
            mach_port_insert_right(task(), self.name.0, self.name.0, MACH_MSG_TYPE_MAKE_SEND)
        };
        check("mach_port_insert_right", code)?;
        Ok(SendRight::adopt(self.name))
    }

    /// Ask for a [`NOTIFY_NO_SENDERS`] message on `notify` when this port has no send rights left. The kernel uses a
    /// send-once right it makes from `notify`.
    ///
    /// The request is made with a make-send count of one, so the notification waits for the port to have had a send
    /// right made (`MAKE_SEND`) first. With a count of zero, a port that has no senders yet is reported at once.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error if notifications are unsupported.
    pub fn request_no_senders(&self, notify: &Self) -> Result<(), MachError> {
        let mut previous = 0;
        // SAFETY: plain names of two receive rights this task owns, and a valid out pointer.
        let code = unsafe {
            mach_port_request_notification(
                task(),
                self.name.0,
                NOTIFY_NO_SENDERS.0,
                1,
                notify.name.0,
                MACH_MSG_TYPE_MAKE_SEND_ONCE,
                &mut previous,
            )
        };
        check("mach_port_request_notification(no senders)", code)?;
        if previous != 0 {
            // A previous registration is replaced and its right is ours to drop.
            drop(SendOnceRight::adopt(PortName(previous)));
        }
        Ok(())
    }
}

impl Drop for ReceiveRight {
    fn drop(&mut self) {
        // SAFETY: plain name; this value owns the one receive reference under it.
        let _ = unsafe { mach_port_mod_refs(task(), self.name.0, MACH_PORT_RIGHT_RECEIVE, -1) };
    }
}

/// The right a reply port arrived as: a send-once right if the client made it for this one request, a send right if
/// it keeps using the port.
#[derive(Debug)]
pub enum ReplyRight {
    /// `MOVE_SEND`.
    Send(SendRight),
    /// `MOVE_SEND_ONCE`.
    Once(SendOnceRight),
}

impl ReplyRight {
    /// The right's name in this task.
    #[must_use]
    pub const fn name(&self) -> PortName {
        match self {
            Self::Send(right) => right.name(),
            Self::Once(right) => right.name(),
        }
    }

    pub(super) fn into_raw(self) -> PortName {
        match self {
            Self::Send(right) => right.into_raw(),
            Self::Once(right) => right.into_raw(),
        }
    }
}

/// A port set: a receive on it returns the messages of its members.
#[derive(Debug)]
pub struct PortSet {
    name: PortName,
}

impl PortSet {
    /// Allocate a port set.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error if the set cannot be allocated.
    pub fn allocate() -> Result<Self, MachError> {
        let mut name = 0;
        // SAFETY: `name` is a valid out pointer and the task port is this task's own.
        let code = unsafe { mach_port_allocate(task(), MACH_PORT_RIGHT_PORT_SET, &mut name) };
        check("mach_port_allocate(set)", code).map(|()| Self {
            name: PortName(name),
        })
    }

    /// Make `port` a member of the set. A member that is dropped leaves the set with its port.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error if `port` is already in a set.
    pub fn add(&self, port: &ReceiveRight) -> Result<(), MachError> {
        // SAFETY: plain names of a port set and a receive right this task owns.
        let code = unsafe { mach_port_move_member(task(), port.name.0, self.name.0) };
        check("mach_port_move_member", code)
    }

    /// The set's name in this task.
    #[must_use]
    pub const fn name(&self) -> PortName {
        self.name
    }
}

impl Drop for PortSet {
    fn drop(&mut self) {
        // SAFETY: plain name; this value owns the one set reference under it.
        let _ = unsafe { mach_port_mod_refs(task(), self.name.0, MACH_PORT_RIGHT_PORT_SET, -1) };
    }
}

/// What [`receive`](super::receive) can wait on: a receive right or a port set.
pub trait Receivable {
    /// The name to receive on.
    fn receive_name(&self) -> PortName;
}

impl Receivable for ReceiveRight {
    fn receive_name(&self) -> PortName {
        self.name
    }
}

impl Receivable for PortSet {
    fn receive_name(&self) -> PortName {
        self.name
    }
}

impl SendRight {
    /// Ask for a [`NOTIFY_DEAD_NAME`] message on `notify` when this right's port is destroyed.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error if notifications are unsupported.
    pub fn request_dead_name(&self, notify: &ReceiveRight) -> Result<(), MachError> {
        let mut previous = 0;
        // SAFETY: plain names of a send right and a receive right this task owns, and a valid out pointer.
        let code = unsafe {
            mach_port_request_notification(
                task(),
                self.name.0,
                NOTIFY_DEAD_NAME.0,
                0,
                notify.name.0,
                MACH_MSG_TYPE_MAKE_SEND_ONCE,
                &mut previous,
            )
        };
        check("mach_port_request_notification(dead name)", code)?;
        if previous != 0 {
            drop(SendOnceRight::adopt(PortName(previous)));
        }
        Ok(())
    }
}

fn service_name(name: &str) -> Result<CString, MachError> {
    CString::new(name).map_err(|_| MachError::BadName)
}

fn bootstrap() -> mach_port_t {
    // SAFETY: libSystem initializes this static before any code runs and never changes it afterwards.
    unsafe { bootstrap_port }
}

/// Check in to `name`, a service of this launchd job, and return its receive right.
///
/// # Errors
///
/// Returns the bootstrap server's error if the job does not declare the service.
pub fn bootstrap_check_in_service(name: &str) -> Result<ReceiveRight, MachError> {
    let name = service_name(name)?;
    let mut port = 0;
    // SAFETY: the name is a NUL-terminated string that outlives the call and `port` is a valid out pointer.
    let code = unsafe { bootstrap_check_in(bootstrap(), name.as_ptr(), &mut port) };
    check("bootstrap_check_in", code).map(|()| ReceiveRight::adopt(PortName(port)))
}

/// Look up the send right registered as `name`.
///
/// # Errors
///
/// Returns the bootstrap server's error if there is no such service.
pub fn bootstrap_look_up_service(name: &str) -> Result<SendRight, MachError> {
    let name = service_name(name)?;
    let mut port = 0;
    // SAFETY: the name is a NUL-terminated string that outlives the call and `port` is a valid out pointer.
    let code = unsafe { bootstrap_look_up(bootstrap(), name.as_ptr(), &mut port) };
    check("bootstrap_look_up", code).map(|()| SendRight::adopt(PortName(port)))
}

/// Register `port` under `name` in this process's bootstrap namespace. Only tests use this: launchd jobs check in
/// instead.
///
/// # Errors
///
/// Returns the bootstrap server's error if the name is taken or the caller may not register.
pub fn bootstrap_register_service(name: &str, port: &SendRight) -> Result<(), MachError> {
    let name = service_name(name)?;
    // SAFETY: the name is a NUL-terminated string that outlives the call. The function takes a
    // `*mut c_char` but only reads it, and the right under `port` is copied by the call.
    let code = unsafe { bootstrap_register(bootstrap(), name.as_ptr().cast_mut(), port.name.0) };
    check("bootstrap_register", code)
}
