//! Mach ports and messages, without any framework, as owned values.
//!
//! This is everything the Mach relay needs from the kernel, and the one place with `unsafe` for it. The rule it
//! enforces for its users: **every port right and every out-of-line region is owned by exactly one Rust value whose
//! `Drop` releases it**, so nothing is released by hand and no code path can forget one.
//!
//! - [`SendRight`], [`SendOnceRight`], [`ReceiveRight`] and the [`ReplyRight`] a reply port can be own one user
//!   reference each. A send-once right that is dropped unused makes the kernel notify its port's receiver, which for a
//!   client waiting on a MIG reply port is an error reply (id 71) and not a hang.
//! - [`ReceivedMessage`] is what [`receive`] returns. Taking a right or region out of it clears that slot, and what is
//!   left when it is dropped is released with `mach_msg_destroy`.
//! - [`Region`] is an out-of-line region the kernel mapped into this task; dropping it unmaps it.
//! - [`OutgoingMessage`] owns what it is going to send. [`OutgoingMessage::send`] either hands everything to the
//!   kernel or releases everything.
//! - [`MemoryObject`] and [`Mapping`] are pages shared through a memory entry.
//!
//! There is no `mach_port_destroy` here: a name can hold send rights this task never made (a receive right's send
//! rights coalesce under its name), so each owned value releases exactly its own reference.
//!
//! A message crosses to the relay's users as bytes laid out as on x86_64 (a header, a body with descriptors, inline
//! data), read and written by `sugarplum-mig`; only the descriptors' rights and regions are handled here. Only libSystem
//! is linked.

mod memory;
mod message;
mod rights;

use std::fmt;
use std::time::Duration;

pub use sugarplum_models::PortName;
use sugarplum_models::{MessageId, Pid};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use mach2::kern_return::KERN_SUCCESS;
use mach2::message::{
    MACH_MSG_TYPE_COPY_SEND, MACH_SEND_INVALID_DEST, MACH_SEND_TIMED_OUT, mach_msg_header_t,
};
use mach2::port::mach_port_t;

pub use memory::{Access, Mapping, MemoryObject, OutOfBounds, mapped_bytes, port_name_count};
pub use message::{
    Descriptor, DescriptorKind, Destination, OutgoingMessage, ReceivedMessage, Region, RightKind,
    receive,
};
pub use rights::{
    PortSet, Receivable, ReceiveRight, ReplyRight, SendOnceRight, SendRight,
    bootstrap_check_in_service, bootstrap_look_up_service, bootstrap_register_service,
};

/// `MACH_NOTIFY_NO_SENDERS`: the id of the message that reports a port has no send rights left.
pub const NOTIFY_NO_SENDERS: MessageId = MessageId(mach2::notify::MACH_NOTIFY_NO_SENDERS);
/// `MACH_NOTIFY_DEAD_NAME`: the id of the message that reports a send right's port was destroyed.
pub const NOTIFY_DEAD_NAME: MessageId = MessageId(mach2::notify::MACH_NOTIFY_DEAD_NAME);

/// `mach_msg_header_t`, in the host's byte order as the kernel reads and writes it.
#[derive(Clone, Copy, FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct Header {
    bits: u32,
    size: u32,
    remote: u32,
    local: u32,
    voucher: u32,
    id: i32,
}

const _: () = assert!(size_of::<Header>() == size_of::<mach_msg_header_t>());
const HEADER_LEN: usize = size_of::<Header>();

/// A `kern_return_t` other than success.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernReturn(pub i32);

impl fmt::Display for KernReturn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#x}", self.0)
    }
}

/// A `mach_msg_return_t` other than success.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsgReturn(pub u32);

impl fmt::Display for MsgReturn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#x}", self.0)
    }
}

/// Why a Mach call failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MachError {
    /// A `kern_return_t` other than success.
    #[error("{call} failed with kern_return {code}")]
    Kernel {
        /// The call that failed.
        call: &'static str,
        /// The return value.
        code: KernReturn,
    },
    /// A `mach_msg_return_t` other than success.
    #[error("{call} failed with mach_msg return {code}")]
    Message {
        /// The call that failed.
        call: &'static str,
        /// The return value.
        code: MsgReturn,
    },
    /// A receive timed out with nothing to read.
    #[error("timed out")]
    TimedOut,
    /// A service name that cannot be passed to the bootstrap server.
    #[error("invalid service name")]
    BadName,
    /// A message buffer shorter than a header, or one whose size field disagrees with its length.
    #[error("malformed message buffer")]
    Malformed,
    /// The kernel delivered a message without the audit trailer, so its sender is unknown; it was dropped.
    #[error("the message has no audit trailer")]
    NoAuditTrailer,
    /// A descriptor index past the message's descriptors, or one already taken.
    #[error("no such descriptor")]
    NoDescriptor,
    /// A port descriptor whose disposition no received message has.
    #[error("a port descriptor with an impossible disposition")]
    BadDisposition,
}

impl MachError {
    /// Whether a send failed because the destination's queue had no room within the timeout.
    #[must_use]
    pub const fn is_send_timeout(&self) -> bool {
        matches!(self, Self::Message { code, .. } if code.0 == MACH_SEND_TIMED_OUT.cast_unsigned())
    }
}

impl MachError {
    /// Whether a send failed because the destination is a dead name: its port was destroyed.
    #[must_use]
    pub const fn is_dead_destination(&self) -> bool {
        matches!(self, Self::Message { code, .. } if code.0 == MACH_SEND_INVALID_DEST.cast_unsigned())
    }
}

const fn check(call: &'static str, code: i32) -> Result<(), MachError> {
    if code == KERN_SUCCESS {
        Ok(())
    } else {
        Err(MachError::Kernel {
            call,
            code: KernReturn(code),
        })
    }
}

fn task() -> mach_port_t {
    // SAFETY: returns the calling task's own port and has no preconditions.
    unsafe { mach2::traps::mach_task_self() }
}

/// Allocate a receive right and give it a send right under the same name, like SkyLight's event port, and keep both
/// for the life of the process: the name is returned for code that stores it as a number.
///
/// # Errors
///
/// Returns the kernel's error if the port or its send right cannot be made. A port without its send right
/// is not left behind.
pub fn allocate_with_send() -> Result<PortName, MachError> {
    let receive = ReceiveRight::allocate()?;
    let send = receive.make_send()?;
    let name = receive.name();
    // The caller keeps the name for good: neither right is released.
    let _ = send.into_raw();
    let _ = receive.into_raw();
    Ok(name)
}

/// Send an empty message with `id` to the send right `port` without blocking, and say how it went.
///
/// # Errors
///
/// Returns the kernel's error. [`MachError::is_send_timeout`] says the queue was full (a wake-up is already pending)
/// and [`MachError::is_dead_destination`] that the port is gone.
pub fn try_wake(port: PortName, id: MessageId) -> Result<(), MachError> {
    let header = Header {
        bits: MACH_MSG_TYPE_COPY_SEND,
        size: HEADER_LEN as u32,
        remote: port.0,
        local: 0,
        voucher: 0,
        id: id.0,
    };
    message::send_raw(header.as_bytes(), Duration::ZERO)
}

/// Send an empty message with `id` to the send right `port` without blocking.
///
/// A full queue counts as success: the reader already has a wake-up pending. Returns whether the message
/// is, or already was, queued.
pub fn wake(port: PortName, id: MessageId) -> bool {
    match try_wake(port, id) {
        Ok(()) => true,
        Err(error) => error.is_send_timeout(),
    }
}

/// Receive one pending message on the receive right `port` without blocking and return its id, or `None` if there is
/// none. Whatever rights and regions the message carried are released.
pub fn receive_id(port: PortName) -> Option<MessageId> {
    let message = message::receive_name(port, Some(Duration::ZERO)).ok()?;
    Some(message.id())
}

/// The sender's pid is word 5 of the audit token.
const AUDIT_PID_WORD: usize = 5;

/// A pid read from an audit trailer.
const fn pid_of(token: [u32; 8]) -> Pid {
    Pid(token[AUDIT_PID_WORD])
}

/// The tests here count the task's port names and mapped memory, which other threads of the same process change: they
/// run one at a time.
#[cfg(test)]
pub(crate) fn exclusive() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
