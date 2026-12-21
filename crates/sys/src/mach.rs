//! Mach ports and messages, without any framework.
//!
//! This is everything the Mach relay needs from the kernel: ports and port sets, the bootstrap server,
//! notifications, whole messages with their audit trailer, and out-of-line memory. Messages cross this
//! interface as byte vectors laid out as on x86_64 (a header, a body with descriptors, inline data). The
//! layout is read and written by `sugarplum_protocol::mach`, so this module never interprets a message.
//! Only libSystem is linked.
//!
//! Region addresses are bare `u64`s: they are the kernel's own addresses in this task, Apple's ABI.

use std::ffi::CString;
use std::fmt;
use std::time::Duration;

pub use sugarplum_models::PortName;
use sugarplum_models::{MessageId, Pid};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use mach2::bootstrap::{bootstrap_check_in, bootstrap_look_up, bootstrap_port, bootstrap_register};
use mach2::kern_return::KERN_SUCCESS;
use mach2::mach_port::{
    mach_port_allocate, mach_port_deallocate, mach_port_destroy, mach_port_insert_right,
    mach_port_mod_refs, mach_port_request_notification,
};
use mach2::message::{
    MACH_MSG_TYPE_COPY_SEND, MACH_MSG_TYPE_MAKE_SEND, MACH_MSG_TYPE_MAKE_SEND_ONCE, MACH_RCV_LARGE,
    MACH_RCV_MSG, MACH_RCV_TIMED_OUT, MACH_RCV_TIMEOUT, MACH_RCV_TOO_LARGE, MACH_SEND_MSG,
    MACH_SEND_TIMED_OUT, MACH_SEND_TIMEOUT, mach_msg, mach_msg_header_t,
};
use mach2::port::{MACH_PORT_RIGHT_PORT_SET, MACH_PORT_RIGHT_RECEIVE, mach_port_t};
use mach2::vm::{mach_vm_allocate, mach_vm_deallocate};
use mach2::vm_statistics::VM_FLAGS_ANYWHERE;

/// `MACH_NOTIFY_NO_SENDERS`: the id of the message that reports a port has no send rights left.
pub const NOTIFY_NO_SENDERS: MessageId = MessageId(mach2::notify::MACH_NOTIFY_NO_SENDERS);
/// `MACH_NOTIFY_DEAD_NAME`: the id of the message that reports a send right's port was destroyed.
pub const NOTIFY_DEAD_NAME: MessageId = MessageId(mach2::notify::MACH_NOTIFY_DEAD_NAME);

/// `MACH_RCV_TRAILER_ELEMENTS(MACH_RCV_TRAILER_AUDIT)`, the 24-bit shift of the trailer element.
const RCV_TRAILER_AUDIT: i32 = 3 << 24;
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

/// `mach_msg_audit_trailer_t`: type, size, sequence number, security token, audit token.
#[derive(Clone, Copy, FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct AuditTrailer {
    kind: u32,
    size: u32,
    sequence: u32,
    security_token: [u32; 2],
    audit_token: [u32; 8],
}

const AUDIT_TRAILER_LEN: usize = size_of::<AuditTrailer>();
const _: () = assert!(AUDIT_TRAILER_LEN == 52);
/// The audit token word that holds the sender's pid.
const AUDIT_PID_WORD: usize = 5;
/// Room for the largest trailer the kernel appends.
const TRAILER_ROOM: usize = 128;
/// A first receive buffer is this big, and a larger message is received by retrying.
const FIRST_RECEIVE: usize = 16 * 1024;

unsafe extern "C" {
    fn mach_port_move_member(
        task: mach_port_t,
        member: mach_port_t,
        after: mach_port_t,
    ) -> mach2::kern_return::kern_return_t;
}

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

/// Allocate a receive right.
///
/// # Errors
///
/// Returns the kernel's error if the port cannot be allocated.
pub fn allocate_receive() -> Result<PortName, MachError> {
    let mut name = 0;
    // SAFETY: `name` is a valid out pointer and the task port is this task's own.
    let code = unsafe { mach_port_allocate(task(), MACH_PORT_RIGHT_RECEIVE, &mut name) };
    check("mach_port_allocate", code).map(|()| PortName(name))
}

/// Allocate a port set.
///
/// # Errors
///
/// Returns the kernel's error if the set cannot be allocated.
pub fn allocate_set() -> Result<PortName, MachError> {
    let mut name = 0;
    // SAFETY: `name` is a valid out pointer and the task port is this task's own.
    let code = unsafe { mach_port_allocate(task(), MACH_PORT_RIGHT_PORT_SET, &mut name) };
    check("mach_port_allocate(set)", code).map(|()| PortName(name))
}

/// Make `port` a member of `set`, so that a receive on the set returns its messages.
///
/// # Errors
///
/// Returns the kernel's error if `port` is not a receive right or `set` is not a set.
pub fn add_to_set(port: PortName, set: PortName) -> Result<(), MachError> {
    // SAFETY: plain names, validated by the kernel.
    let code = unsafe { mach_port_move_member(task(), port.0, set.0) };
    check("mach_port_move_member", code)
}

/// Remove `port` from whatever set it is in.
///
/// # Errors
///
/// Returns the kernel's error if `port` is not a receive right.
pub fn remove_from_set(port: PortName) -> Result<(), MachError> {
    // SAFETY: plain names, validated by the kernel.
    let code = unsafe { mach_port_move_member(task(), port.0, 0) };
    check("mach_port_move_member", code)
}

/// Give the receive right `port` a send right under the same name.
///
/// # Errors
///
/// Returns the kernel's error if `port` is not a receive right.
pub fn insert_send_right(port: PortName) -> Result<(), MachError> {
    // SAFETY: plain names, validated by the kernel.
    let code = unsafe { mach_port_insert_right(task(), port.0, port.0, MACH_MSG_TYPE_MAKE_SEND) };
    check("mach_port_insert_right", code)
}

/// Give up one user reference to the send or dead-name right `name`.
///
/// # Errors
///
/// Returns the kernel's error if there is no such right.
pub fn deallocate(name: PortName) -> Result<(), MachError> {
    // SAFETY: plain name, validated by the kernel.
    let code = unsafe { mach_port_deallocate(task(), name.0) };
    check("mach_port_deallocate", code)
}

/// Destroy every right this task has under `name`. A receive right's queued messages are dropped and
/// its send rights elsewhere become dead names.
///
/// # Errors
///
/// Returns the kernel's error if there is no such name.
pub fn destroy(name: PortName) -> Result<(), MachError> {
    // SAFETY: plain name, validated by the kernel.
    let code = unsafe { mach_port_destroy(task(), name.0) };
    check("mach_port_destroy", code)
}

/// Drop the receive right of a port set or port without destroying send rights held under the name.
///
/// # Errors
///
/// Returns the kernel's error if the name is not a receive right.
pub fn release_receive(name: PortName) -> Result<(), MachError> {
    // SAFETY: plain name, validated by the kernel.
    let code = unsafe { mach_port_mod_refs(task(), name.0, MACH_PORT_RIGHT_RECEIVE, -1) };
    check("mach_port_mod_refs", code)
}

/// Allocate a receive right and give it a send right under the same name, like SkyLight's event port.
///
/// # Errors
///
/// Returns the kernel's error if the port or its send right cannot be made. A port without its send right
/// is not left behind.
pub fn allocate_with_send() -> Result<PortName, MachError> {
    let port = allocate_receive()?;
    if let Err(error) = insert_send_right(port) {
        let _ = release_receive(port);
        return Err(error);
    }
    Ok(port)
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
pub fn bootstrap_check_in_service(name: &str) -> Result<PortName, MachError> {
    let name = service_name(name)?;
    let mut port = 0;
    // SAFETY: the name is a NUL-terminated string that outlives the call and `port` is a valid out pointer.
    let code = unsafe { bootstrap_check_in(bootstrap(), name.as_ptr(), &mut port) };
    check("bootstrap_check_in", code).map(|()| PortName(port))
}

/// Look up the send right registered as `name`.
///
/// # Errors
///
/// Returns the bootstrap server's error if there is no such service.
pub fn bootstrap_look_up_service(name: &str) -> Result<PortName, MachError> {
    let name = service_name(name)?;
    let mut port = 0;
    // SAFETY: the name is a NUL-terminated string that outlives the call and `port` is a valid out pointer.
    let code = unsafe { bootstrap_look_up(bootstrap(), name.as_ptr(), &mut port) };
    check("bootstrap_look_up", code).map(|()| PortName(port))
}

/// Register `port`, which needs a send right, under `name` in this process's bootstrap namespace. Only
/// tests use this: launchd jobs check in instead.
///
/// # Errors
///
/// Returns the bootstrap server's error if the name is taken or the caller may not register.
pub fn bootstrap_register_service(name: &str, port: PortName) -> Result<(), MachError> {
    let name = service_name(name)?;
    // SAFETY: the name is a NUL-terminated string that outlives the call. The function takes a
    // `*mut c_char` but only reads it.
    let code = unsafe { bootstrap_register(bootstrap(), name.as_ptr().cast_mut(), port.0) };
    check("bootstrap_register", code)
}

/// Ask for a message with `id` ([`NOTIFY_NO_SENDERS`]) on `notify`, which must have a receive right
/// here, when `port` has no send rights left. The kernel uses a send-once right it makes from `notify`.
///
/// The request is made with a make-send count of one, so the notification waits for the port to have had
/// a send right made (`MAKE_SEND`) first. With a count of zero, a port that has no senders yet is
/// reported at once.
///
/// # Errors
///
/// Returns the kernel's error if `port` is not a receive right or notifications are unsupported.
pub fn request_no_senders(port: PortName, notify: PortName) -> Result<(), MachError> {
    let mut previous = 0;
    // SAFETY: plain names and a valid out pointer.
    let code = unsafe {
        mach_port_request_notification(
            task(),
            port.0,
            NOTIFY_NO_SENDERS.0,
            1,
            notify.0,
            MACH_MSG_TYPE_MAKE_SEND_ONCE,
            &mut previous,
        )
    };
    check("mach_port_request_notification(no senders)", code)?;
    if previous != 0 {
        // A previous registration is replaced and its right is ours to drop.
        let _ = deallocate(PortName(previous));
    }
    Ok(())
}

/// Ask for a [`NOTIFY_DEAD_NAME`] message on `notify` when the send right `name` becomes a dead name.
///
/// # Errors
///
/// Returns the kernel's error if `name` is not a send right or notifications are unsupported.
pub fn request_dead_name(name: PortName, notify: PortName) -> Result<(), MachError> {
    let mut previous = 0;
    // SAFETY: plain names and a valid out pointer.
    let code = unsafe {
        mach_port_request_notification(
            task(),
            name.0,
            NOTIFY_DEAD_NAME.0,
            0,
            notify.0,
            MACH_MSG_TYPE_MAKE_SEND_ONCE,
            &mut previous,
        )
    };
    check("mach_port_request_notification(dead name)", code)?;
    if previous != 0 {
        let _ = deallocate(PortName(previous));
    }
    Ok(())
}

/// A message as received: its bytes from the header to the end of the body, and what the kernel says
/// about the sender.
#[derive(Clone, Debug)]
pub struct Received {
    /// The message, header first. Port descriptors name rights now owned by this task, and
    /// out-of-line descriptors hold addresses in this task's memory ([`take_region`]).
    pub bytes: Vec<u8>,
    /// The sender's pid from the audit trailer, if the kernel supplied one.
    pub pid: Option<Pid>,
}

/// An 8-byte aligned buffer, because `mach_msg` wants a header it can read words from.
struct Buffer(Vec<u64>);

impl Buffer {
    fn new(len: usize) -> Self {
        Self(vec![0; len.div_ceil(8)])
    }

    const fn bytes(&self) -> &[u8] {
        // SAFETY: a `u64` slice may be viewed as bytes, which have no alignment or validity requirements.
        unsafe { std::slice::from_raw_parts(self.0.as_ptr().cast(), self.0.len() * 8) }
    }

    const fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as in `bytes`, and the exclusive borrow of the buffer covers the exclusive slice.
        unsafe { std::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast(), self.0.len() * 8) }
    }

    const fn header(&mut self) -> *mut mach_msg_header_t {
        self.0.as_mut_ptr().cast()
    }
}

/// Receive one message from `source`, a port or a port set, waiting at most `timeout` (forever for
/// `None`). The message is received whole however large it is, and with the audit trailer.
///
/// # Errors
///
/// Returns [`MachError::TimedOut`] if nothing arrived in time, and the kernel's error otherwise.
pub fn receive(source: PortName, timeout: Option<Duration>) -> Result<Received, MachError> {
    let mut option = MACH_RCV_MSG | MACH_RCV_LARGE | RCV_TRAILER_AUDIT;
    let millis = timeout.map_or(0, |wait| {
        u32::try_from(wait.as_millis()).unwrap_or(u32::MAX)
    });
    if timeout.is_some() {
        option |= MACH_RCV_TIMEOUT;
    }
    let mut room = FIRST_RECEIVE;
    /// Cut a received buffer into the message and the sender's pid.
    fn finish(buffer: &Buffer) -> Result<Received, MachError> {
        let bytes = buffer.bytes();
        let (header, _) = Header::read_from_prefix(bytes).map_err(|_| MachError::Malformed)?;
        let size = header.size as usize;
        let message = bytes.get(..size).ok_or(MachError::Malformed)?;
        // The audit token holds the pid in its sixth word; a kernel that sends a shorter trailer has none.
        let pid = AuditTrailer::read_from_prefix(&bytes[size..])
            .ok()
            .filter(|(trailer, _)| trailer.size as usize >= AUDIT_TRAILER_LEN)
            .map(|(trailer, _)| Pid(trailer.audit_token[AUDIT_PID_WORD]));
        Ok(Received {
            bytes: message.to_vec(),
            pid,
        })
    }
    loop {
        let mut buffer = Buffer::new(room + TRAILER_ROOM);
        let capacity = u32::try_from(room + TRAILER_ROOM).unwrap_or(u32::MAX);
        // SAFETY: the buffer is at least `capacity` bytes and aligned, and the kernel writes within it.
        let code = unsafe { mach_msg(buffer.header(), option, 0, capacity, source.0, millis, 0) };
        match code {
            0 => return finish(&buffer),
            MACH_RCV_TIMED_OUT => return Err(MachError::TimedOut),
            MACH_RCV_TOO_LARGE => {
                // With MACH_RCV_LARGE the message stays queued and the header says how big it is.
                let needed = Header::read_from_prefix(buffer.bytes())
                    .map_or(0, |(header, _)| header.size as usize);
                if needed <= room {
                    return Err(MachError::Message {
                        call: "mach_msg(receive)",
                        code: MsgReturn(code.cast_unsigned()),
                    });
                }
                room = needed;
            }
            code => {
                return Err(MachError::Message {
                    call: "mach_msg(receive)",
                    code: MsgReturn(code.cast_unsigned()),
                });
            }
        }
    }
}

/// Send a whole message, header first, waiting at most `timeout`.
///
/// Rights named in the message are consumed as its dispositions say. On error the kernel has not
/// consumed them, except that a failed send of a complex message may drop the descriptors.
///
/// # Errors
///
/// Returns [`MachError::Malformed`] if the header's size does not match the buffer, and the kernel's
/// error otherwise.
pub fn send(message: &[u8], timeout: Duration) -> Result<(), MachError> {
    let (header, _) = Header::read_from_prefix(message).map_err(|_| MachError::Malformed)?;
    let size = header.size;
    if size as usize != message.len() {
        return Err(MachError::Malformed);
    }
    let mut buffer = Buffer::new(message.len());
    buffer.bytes_mut()[..message.len()].copy_from_slice(message);
    let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: the buffer holds `size` bytes of message, aligned, and is not read after the call.
    let code = unsafe {
        mach_msg(
            buffer.header(),
            MACH_SEND_MSG | MACH_SEND_TIMEOUT,
            size,
            0,
            0,
            millis,
            0,
        )
    };
    if code == 0 {
        Ok(())
    } else {
        Err(MachError::Message {
            call: "mach_msg(send)",
            code: MsgReturn(code.cast_unsigned()),
        })
    }
}

/// Send an empty message with `id` to `port` without blocking.
///
/// A full queue counts as success: the reader already has a wake-up pending. Returns whether the message
/// is, or already was, queued.
pub fn wake(port: PortName, id: MessageId) -> bool {
    let message = Header {
        bits: MACH_MSG_TYPE_COPY_SEND,
        size: size_of::<Header>() as u32,
        remote: port.0,
        local: 0,
        voucher: 0,
        id: id.0,
    };
    match send(message.as_bytes(), Duration::ZERO) {
        Ok(()) => true,
        Err(MachError::Message { code, .. }) => code.0 == MACH_SEND_TIMED_OUT.cast_unsigned(),
        Err(_) => false,
    }
}

/// Receive one pending message on `port` without blocking and return its id, or `None` if there is none.
pub fn receive_id(port: PortName) -> Option<MessageId> {
    let received = receive(port, Some(Duration::ZERO)).ok()?;
    let (header, _) = Header::read_from_prefix(&received.bytes).ok()?;
    Some(MessageId(header.id))
}

/// Copy a received out-of-line region and give its memory back.
///
/// `address` and `size` must come from an out-of-line descriptor of a message that [`receive`] just
/// returned and that is not used again: the kernel allocated the region for this task when it delivered
/// the message.
///
/// # Errors
///
/// Returns the kernel's error if the region cannot be deallocated; the bytes are lost then.
pub fn take_region(address: u64, size: usize) -> Result<Vec<u8>, MachError> {
    if size == 0 {
        return Ok(Vec::new());
    }
    // SAFETY: the kernel mapped `size` bytes at `address` for this task when it delivered the message.
    let bytes = unsafe { std::slice::from_raw_parts(address as *const u8, size) }.to_vec();
    // SAFETY: plain task, address and size of the region just copied.
    let code = unsafe { mach_vm_deallocate(task(), address, size as u64) };
    check("mach_vm_deallocate", code)?;
    Ok(bytes)
}

/// Allocate a fresh region holding `bytes` for an out-of-line descriptor sent with deallocate set, and
/// return its address.
///
/// # Errors
///
/// Returns the kernel's error if the region cannot be allocated.
pub fn make_region(bytes: &[u8]) -> Result<u64, MachError> {
    let mut address = 0;
    // SAFETY: `address` is a valid out pointer and the task port is this task's own.
    let code =
        unsafe { mach_vm_allocate(task(), &mut address, bytes.len() as u64, VM_FLAGS_ANYWHERE) };
    check("mach_vm_allocate", code)?;
    // SAFETY: the kernel just mapped `bytes.len()` writable bytes at `address`, which nothing else uses.
    let region = unsafe { std::slice::from_raw_parts_mut(address as *mut u8, bytes.len()) };
    region.copy_from_slice(bytes);
    Ok(address)
}

/// Give back a region made with [`make_region`] that was not sent.
///
/// # Errors
///
/// Returns the kernel's error if the region is not mapped.
pub fn free_region(address: u64, size: usize) -> Result<(), MachError> {
    // SAFETY: plain task, address and size, validated by the kernel.
    let code = unsafe { mach_vm_deallocate(task(), address, size as u64) };
    check("mach_vm_deallocate", code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(id: i32, remote: PortName, bits: u32, size: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        for word in [bits, size as u32, remote.0, 0, 0] {
            bytes.extend_from_slice(&word.to_ne_bytes());
        }
        bytes.extend_from_slice(&id.to_ne_bytes());
        bytes
    }

    #[test]
    fn a_message_round_trips_with_its_sender_pid() {
        let port = allocate_receive().unwrap();
        insert_send_right(port).unwrap();
        let bits = 19; // MACH_MSG_TYPE_COPY_SEND as the remote disposition
        let mut message = header(0x1234, port, bits, 28);
        message.extend_from_slice(&[1, 2, 3, 4]);
        message[4..8].copy_from_slice(&28u32.to_ne_bytes());
        send(&message, Duration::from_secs(1)).unwrap();
        let received = receive(port, Some(Duration::from_secs(1))).unwrap();
        assert_eq!(&received.bytes[24..], &[1, 2, 3, 4]);
        assert_eq!(received.pid, Some(Pid::current()));
        assert!(matches!(
            receive(port, Some(Duration::from_millis(10))),
            Err(MachError::TimedOut)
        ));
        destroy(port).unwrap();
    }

    #[test]
    fn a_message_larger_than_the_first_buffer_is_received_whole() {
        let port = allocate_receive().unwrap();
        insert_send_right(port).unwrap();
        let size = FIRST_RECEIVE * 3;
        let mut message = header(7, port, 19, size);
        message.resize(size, 0xab);
        message[4..8].copy_from_slice(&(size as u32).to_ne_bytes());
        // The default queue limit is five messages, and one is enough.
        send(&message, Duration::from_secs(1)).unwrap();
        let received = receive(port, Some(Duration::from_secs(1))).unwrap();
        assert_eq!(received.bytes.len(), size);
        assert!(received.bytes[24..].iter().all(|&byte| byte == 0xab));
        destroy(port).unwrap();
    }

    #[test]
    fn a_port_set_delivers_its_members_messages() {
        let set = allocate_set().unwrap();
        let port = allocate_receive().unwrap();
        insert_send_right(port).unwrap();
        add_to_set(port, set).unwrap();
        let message = header(9, port, 19, 24);
        send(&message, Duration::from_secs(1)).unwrap();
        let received = receive(set, Some(Duration::from_secs(1))).unwrap();
        assert_eq!(received.bytes.len(), 24);
        destroy(port).unwrap();
        destroy(set).unwrap();
    }

    #[test]
    fn out_of_line_regions_are_copied_in_and_out() {
        let address = make_region(b"hello region").unwrap();
        assert_eq!(take_region(address, 12).unwrap(), b"hello region");
    }

    #[test]
    fn a_bootstrap_name_can_be_registered_and_looked_up() {
        let port = allocate_receive().unwrap();
        insert_send_right(port).unwrap();
        let name = format!("org.sugarplum.sys-test.{}", std::process::id());
        bootstrap_register_service(&name, port).unwrap();
        assert_ne!(bootstrap_look_up_service(&name).unwrap(), PortName::NULL);
        assert!(bootstrap_look_up_service("org.sugarplum.no-such-service").is_err());
        destroy(port).unwrap();
    }
}
