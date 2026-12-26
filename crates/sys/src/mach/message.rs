//! Whole messages with their rights and regions as owned values.

use std::mem::offset_of;
use std::time::Duration;

use mach2::message::{
    MACH_MSG_PHYSICAL_COPY, MACH_MSG_TYPE_COPY_SEND, MACH_MSG_TYPE_MAKE_SEND,
    MACH_MSG_TYPE_MAKE_SEND_ONCE, MACH_MSG_TYPE_MOVE_RECEIVE, MACH_MSG_TYPE_MOVE_SEND,
    MACH_MSG_TYPE_MOVE_SEND_ONCE, MACH_RCV_LARGE, MACH_RCV_MSG, MACH_RCV_TIMED_OUT,
    MACH_RCV_TIMEOUT, MACH_RCV_TOO_LARGE, MACH_SEND_MSG, MACH_SEND_TIMEOUT, mach_msg,
    mach_msg_destroy, mach_msg_header_t,
};
use mach2::vm::{mach_vm_allocate, mach_vm_deallocate};
use mach2::vm_statistics::VM_FLAGS_ANYWHERE;
use sugarplum_models::{MessageId, Pid, PortName};

use super::raw::{
    AUDIT_TRAILER_LEN, AuditTrailer, HEADER_LEN, Header, KIND_AT, KIND_GUARDED, KIND_GUARDED_OOL,
    KIND_OOL, KIND_OOL_PORTS, KIND_OOL_VOLATILE, KIND_PORT, OOL_DESCRIPTOR_LEN, OolDescriptor,
    OolPortsDescriptor, PORT_DESCRIPTOR_LEN, PortDescriptor, Raw,
};
use super::rights::{Receivable, ReceiveRight, ReplyRight, SendOnceRight, SendRight};
use super::{MachError, MsgReturn, check, task};

/// `MACH_RCV_TRAILER_ELEMENTS(MACH_RCV_TRAILER_AUDIT)`, the 24-bit shift of the trailer element.
const RCV_TRAILER_AUDIT: i32 = 3 << 24;

/// Room for the largest trailer the kernel appends.
const TRAILER_ROOM: usize = 128;
/// A first receive buffer is this big, and a larger message is received by retrying.
const FIRST_RECEIVE: usize = 16 * 1024;

/// `MACH_MSGH_BITS_COMPLEX`.
const COMPLEX: u32 = 0x8000_0000;
/// `MACH_PORT_DEAD`.
const PORT_DEAD: u32 = u32::MAX;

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

    /// Release every right and region the message in the buffer still holds.
    ///
    /// `mach_msg_destroy` alone would leave some regions mapped, although every region in a received message, or in one a
    /// failed send gave back, is this task's:
    /// - it unmaps a region only if the descriptor's `deallocate` byte is set, and the kernel clears that byte when it
    ///   hands over a region that was sent with `MACH_MSG_PHYSICAL_COPY`;
    /// - it skips a volatile region. Its descriptor has the layout of an ordinary one, so it is released as one.
    ///
    /// A guarded port descriptor has no memory, and its flags are where the others have `deallocate`.
    fn destroy(&mut self) {
        let regions: Vec<(usize, u8)> = descriptors(self.bytes())
            .filter(|&(_, kind)| matches!(kind, KIND_OOL | KIND_OOL_PORTS | KIND_OOL_VOLATILE))
            .collect();
        for (at, kind) in regions {
            OolDescriptor::update(&mut self.bytes_mut()[at..], |ool| {
                ool.deallocate = 1;
                if kind == KIND_OOL_VOLATILE {
                    ool.kind = KIND_OOL;
                }
            });
        }
        // SAFETY: the buffer holds a whole message with a valid header, as the kernel left it after a receive or a
        // failed send, or as this module built it, and the message is not used again.
        unsafe { mach_msg_destroy(self.header()) };
    }
}

/// Where each descriptor of `message` starts, and its kind byte. It stops at the end of the message, and after a kind whose
/// length is not known.
fn descriptors(message: &[u8]) -> impl Iterator<Item = (usize, u8)> {
    let word = |at: usize| {
        message
            .get(at..at + 4)
            .and_then(|word| word.try_into().ok())
            .map_or(0, u32::from_ne_bytes)
    };
    let count = if word(offset_of!(Header, bits)) & COMPLEX == 0 {
        0
    } else {
        word(HEADER_LEN)
    };
    let mut at = HEADER_LEN + size_of::<u32>();
    (0..count).map_while(move |_| {
        let found = (at, *message.get(at + KIND_AT)?);
        at += match found.1 {
            KIND_PORT => PORT_DESCRIPTOR_LEN,
            KIND_OOL | KIND_OOL_PORTS | KIND_OOL_VOLATILE | KIND_GUARDED | KIND_GUARDED_OOL => {
                OOL_DESCRIPTOR_LEN
            }
            _ => message.len(),
        };
        Some(found)
    })
}

/// An out-of-line region the kernel mapped into this task. Dropping it unmaps it.
#[derive(Debug)]
pub struct Region {
    address: u64,
    size: usize,
}

impl Region {
    /// The size in bytes.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.size
    }

    /// Whether the region has no bytes. A region that has none is never made: this is false for every value.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.size == 0
    }

    /// Copy the region's bytes out.
    #[must_use]
    pub fn to_vec(&self) -> Vec<u8> {
        // SAFETY: the kernel mapped `size` bytes at `address` for this task, and this value owns the mapping until it
        // is dropped. Nothing else in this task writes it.
        unsafe { std::slice::from_raw_parts(self.address as *const u8, self.size) }.to_vec()
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: plain task, and the address and size of the region this value owns.
        let _ = unsafe { mach_vm_deallocate(task(), self.address, self.size as u64) };
    }
}

/// What a received message's descriptor carried, now owned.
#[derive(Debug)]
pub enum Descriptor {
    /// A port descriptor naming no port (null or dead): nothing is owned.
    NoPort,
    /// A send right.
    Send(SendRight),
    /// A send-once right.
    SendOnce(SendOnceRight),
    /// A receive right.
    Receive(ReceiveRight),
    /// An out-of-line region with bytes. A zero-length one is [`Descriptor::NoPort`]: it owns nothing.
    Region(Region),
}

/// The kind of a descriptor, before anything is taken out of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DescriptorKind {
    /// A port descriptor that carries a right, with the disposition it arrived as.
    Port {
        /// The right it carries.
        right: RightKind,
    },
    /// A port descriptor that names no port.
    NoPort,
    /// An out-of-line region of this many bytes.
    Region {
        /// Its size.
        size: usize,
    },
    /// Anything else (out-of-line ports, guarded ports, volatile memory): not carried, released with the message.
    Unsupported(u8),
}

/// The kind of right a port descriptor carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RightKind {
    /// A send right.
    Send,
    /// A send-once right.
    SendOnce,
    /// A receive right.
    Receive,
}

/// A message as received. Not `Clone`: it owns every right and region still in it, and dropping it releases them.
/// Taking a right or a region out clears its slot first, so nothing is released twice.
pub struct ReceivedMessage {
    buffer: Buffer,
    size: usize,
    pid: Pid,
}

impl std::fmt::Debug for ReceivedMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReceivedMessage")
            .field("id", &self.id())
            .field("size", &self.size)
            .field("pid", &self.pid)
            .finish_non_exhaustive()
    }
}

impl ReceivedMessage {
    fn header(&self) -> Header {
        Header::read(self.buffer.bytes()).unwrap_or_else(unreachable_header)
    }

    fn set_header(&mut self, header: &Header) {
        // The buffer always holds at least a header: `receive` checked it before building this value.
        header.write(self.buffer.bytes_mut());
    }

    /// The message id.
    #[must_use]
    pub fn id(&self) -> MessageId {
        MessageId(self.header().id)
    }

    /// The message's size in bytes, from the header to the end of the body.
    #[must_use]
    pub const fn size(&self) -> usize {
        self.size
    }

    /// The sender's pid, from the audit trailer.
    #[must_use]
    pub const fn pid(&self) -> Pid {
        self.pid
    }

    /// The name of the port the message was received on, as the kernel wrote it in the header.
    #[must_use]
    pub fn destination(&self) -> PortName {
        PortName(self.header().local)
    }

    /// The message from its header to the end of its body: port descriptors name rights this value owns, and
    /// out-of-line descriptors hold addresses of regions it owns. Read it, and take what it names with
    /// [`ReceivedMessage::take_descriptor`] and [`ReceivedMessage::take_reply`].
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.buffer.bytes()[..self.size]
    }

    /// The reply right, if the message has a valid one. The slot is cleared.
    pub fn take_reply(&mut self) -> Option<ReplyRight> {
        let mut header = self.header();
        let name = header.remote;
        let disposition = header.bits & 0xff;
        if name == 0 || name == PORT_DEAD {
            return None;
        }
        let right = match disposition {
            MACH_MSG_TYPE_MOVE_SEND => ReplyRight::Send(SendRight::adopt(PortName(name))),
            MACH_MSG_TYPE_MOVE_SEND_ONCE => ReplyRight::Once(SendOnceRight::adopt(PortName(name))),
            // Any other disposition on a received reply port is not a right this task owns; leave it to the destroy.
            _ => return None,
        };
        header.remote = 0;
        header.bits &= !0xff;
        self.set_header(&header);
        Some(right)
    }

    /// Where descriptor `index` starts in the buffer, and its kind byte.
    fn locate(&self, index: usize) -> Option<(usize, u8)> {
        descriptors(self.bytes()).nth(index)
    }

    /// How many descriptors the message has.
    #[must_use]
    pub fn descriptor_count(&self) -> usize {
        if self.header().bits & COMPLEX == 0 {
            return 0;
        }
        self.bytes()
            .get(HEADER_LEN..HEADER_LEN + 4)
            .and_then(|count| count.try_into().ok())
            .map_or(0, |count| u32::from_ne_bytes(count) as usize)
    }

    /// The kind of descriptor `index`, with nothing taken out of it.
    ///
    /// # Errors
    ///
    /// Returns [`MachError::NoDescriptor`] if there is no such descriptor, and [`MachError::BadDisposition`] for a
    /// port descriptor with a disposition no received message has.
    pub fn descriptor_kind(&self, index: usize) -> Result<DescriptorKind, MachError> {
        let (at, kind) = self.locate(index).ok_or(MachError::NoDescriptor)?;
        let slot = &self.bytes()[at..];
        match kind {
            KIND_PORT => {
                let port = PortDescriptor::read(slot).ok_or(MachError::NoDescriptor)?;
                if port.name == 0 || port.name == PORT_DEAD {
                    return Ok(DescriptorKind::NoPort);
                }
                match u32::from(port.disposition) {
                    MACH_MSG_TYPE_MOVE_SEND => Ok(DescriptorKind::Port {
                        right: RightKind::Send,
                    }),
                    MACH_MSG_TYPE_MOVE_SEND_ONCE => Ok(DescriptorKind::Port {
                        right: RightKind::SendOnce,
                    }),
                    MACH_MSG_TYPE_MOVE_RECEIVE => Ok(DescriptorKind::Port {
                        right: RightKind::Receive,
                    }),
                    _ => Err(MachError::BadDisposition),
                }
            }
            KIND_OOL => {
                let ool = OolDescriptor::read(slot).ok_or(MachError::NoDescriptor)?;
                Ok(DescriptorKind::Region {
                    size: ool.size as usize,
                })
            }
            other => Ok(DescriptorKind::Unsupported(other)),
        }
    }

    /// Take descriptor `index` out of the message: the right or region it carries becomes an owned value and the slot
    /// is cleared, so dropping the message does not release it again. An unsupported descriptor is not taken: it stays
    /// in the message and is released with it.
    ///
    /// # Errors
    ///
    /// Returns [`MachError::NoDescriptor`] if there is no such descriptor or it was taken, and
    /// [`MachError::BadDisposition`] for an impossible disposition.
    pub fn take_descriptor(&mut self, index: usize) -> Result<Descriptor, MachError> {
        let kind = self.descriptor_kind(index)?;
        let (at, _) = self.locate(index).ok_or(MachError::NoDescriptor)?;
        let slot = &mut self.buffer.bytes_mut()[at..];
        match kind {
            DescriptorKind::NoPort => Ok(Descriptor::NoPort),
            DescriptorKind::Port { right } => {
                // The name 0 is not a right: `mach_msg_destroy` skips it.
                let name =
                    PortDescriptor::update(slot, |port| PortName(std::mem::take(&mut port.name)));
                Ok(match right {
                    RightKind::Send => Descriptor::Send(SendRight::adopt(name)),
                    RightKind::SendOnce => Descriptor::SendOnce(SendOnceRight::adopt(name)),
                    RightKind::Receive => Descriptor::Receive(ReceiveRight::adopt(name)),
                })
            }
            DescriptorKind::Region { size } => {
                // Address 0 and size 0 are what `mach_msg_destroy` skips.
                let address = OolDescriptor::update(slot, |ool| {
                    ool.size = 0;
                    std::mem::take(&mut ool.address)
                });
                if size == 0 || address == 0 {
                    return Ok(Descriptor::NoPort);
                }
                Ok(Descriptor::Region(Region { address, size }))
            }
            DescriptorKind::Unsupported(_) => Err(MachError::NoDescriptor),
        }
    }
}

#[cold]
const fn unreachable_header() -> Header {
    // A received message always holds a whole header: `receive` refuses anything shorter.
    Header {
        bits: 0,
        size: 0,
        remote: 0,
        local: 0,
        voucher: 0,
        id: 0,
    }
}

impl Drop for ReceivedMessage {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

/// Receive one message from `source`, a receive right or a port set, waiting at most `timeout` (forever for `None`).
/// The message is received whole however large it is, and with the audit trailer.
///
/// # Errors
///
/// Returns [`MachError::TimedOut`] if nothing arrived in time, [`MachError::NoAuditTrailer`] (the message dropped and
/// its rights released) if the kernel gave no audit trailer, and the kernel's error otherwise.
pub fn receive(
    source: &impl Receivable,
    timeout: Option<Duration>,
) -> Result<ReceivedMessage, MachError> {
    receive_name(source.receive_name(), timeout)
}

pub(super) fn receive_name(
    source: PortName,
    timeout: Option<Duration>,
) -> Result<ReceivedMessage, MachError> {
    let mut option = MACH_RCV_MSG | MACH_RCV_LARGE | RCV_TRAILER_AUDIT;
    let millis = timeout.map_or(0, |wait| {
        u32::try_from(wait.as_millis()).unwrap_or(u32::MAX)
    });
    if timeout.is_some() {
        option |= MACH_RCV_TIMEOUT;
    }
    let mut room = FIRST_RECEIVE;
    loop {
        let mut buffer = Buffer::new(room + TRAILER_ROOM);
        let capacity = u32::try_from(room + TRAILER_ROOM).unwrap_or(u32::MAX);
        // SAFETY: the buffer is at least `capacity` bytes and aligned, and the kernel writes within it.
        let code = unsafe { mach_msg(buffer.header(), option, 0, capacity, source.0, millis, 0) };
        match code {
            0 => return finish(buffer),
            MACH_RCV_TIMED_OUT => return Err(MachError::TimedOut),
            MACH_RCV_TOO_LARGE => {
                // With MACH_RCV_LARGE the message stays queued and the header says how big it is.
                let needed = Header::read(buffer.bytes()).map_or(0, |header| header.size as usize);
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

/// Wrap a buffer the kernel just filled. Anything wrong with it still drops the message whole.
fn finish(buffer: Buffer) -> Result<ReceivedMessage, MachError> {
    let size = Header::read(buffer.bytes()).map_or(0, |header| header.size as usize);
    let mut message = ReceivedMessage {
        buffer,
        size,
        pid: Pid(0),
    };
    // Whatever is wrong from here on, dropping `message` releases everything in it.
    if size < HEADER_LEN || size + AUDIT_TRAILER_LEN > message.buffer.bytes().len() {
        return Err(MachError::Malformed);
    }
    let trailer = AuditTrailer::read(&message.buffer.bytes()[size..])
        .filter(|trailer| trailer.size as usize >= AUDIT_TRAILER_LEN)
        .ok_or(MachError::NoAuditTrailer)?;
    message.pid = trailer.pid();
    Ok(message)
}

/// Where an [`OutgoingMessage`] goes.
pub enum Destination<'a> {
    /// A reply right, moved into the message: the kernel consumes it when the message is sent, and it is released if
    /// the message is not.
    Reply(ReplyRight),
    /// A send right the sender keeps: the message copies it.
    Send(&'a SendRight),
}

/// A message to send, which owns the rights and regions it is going to move. [`OutgoingMessage::send`] either hands
/// them all to the kernel or releases them all, and dropping an unsent message releases them too.
pub struct OutgoingMessage {
    buffer: Buffer,
    size: usize,
    /// Set once the kernel has taken the message, so `Drop` does not destroy it.
    consumed: bool,
}

impl std::fmt::Debug for OutgoingMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutgoingMessage")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl OutgoingMessage {
    /// A message from its bytes, header first, with the header's size equal to the length. Its descriptors name nothing
    /// yet: fill each with [`OutgoingMessage::move_right`], [`OutgoingMessage::copy_right`],
    /// [`OutgoingMessage::make_send`] or [`OutgoingMessage::region`], and give it a destination with
    /// [`OutgoingMessage::to`]. The header's port fields are overwritten.
    ///
    /// # Errors
    ///
    /// Returns [`MachError::Malformed`], and releases nothing that the bytes name, if:
    /// - they are shorter than a header, or the header's size is not their length;
    /// - the message is complex and ends before its descriptor count;
    /// - it has fewer whole descriptors than its count says;
    /// - a descriptor is not a port, an out-of-line region or an array of ports.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, MachError> {
        let header = Header::read(bytes).ok_or(MachError::Malformed)?;
        if header.size as usize != bytes.len() {
            return Err(MachError::Malformed);
        }
        let mut count = 0;
        if header.bits & COMPLEX != 0 {
            count = bytes[HEADER_LEN..]
                .first_chunk()
                .map(|&count| u32::from_ne_bytes(count))
                .ok_or(MachError::Malformed)?;
        }
        // Until every descriptor is blank, the bytes name rights and regions that are not this message's to release: the
        // value whose `Drop` releases them is made last.
        let mut buffer = Buffer::new(bytes.len());
        let message = &mut buffer.bytes_mut()[..bytes.len()];
        message.copy_from_slice(bytes);
        // No port named yet: a descriptor the caller leaves alone must not name whatever number the bytes held.
        Header {
            bits: header.bits & COMPLEX,
            remote: 0,
            local: 0,
            voucher: 0,
            ..header
        }
        .write(message);
        for (at, kind) in descriptors(bytes) {
            let slot = &mut message[at..];
            match kind {
                KIND_PORT => PortDescriptor::update(slot, |port| {
                    port.name = 0;
                    port.disposition = MACH_MSG_TYPE_COPY_SEND as u8;
                }),
                KIND_OOL | KIND_OOL_PORTS if slot.len() >= OOL_DESCRIPTOR_LEN => {
                    OolDescriptor::update(slot, |ool| {
                        ool.address = 0;
                        ool.size = 0;
                    });
                }
                _ => return Err(MachError::Malformed),
            }
            count -= 1;
        }
        if count != 0 {
            return Err(MachError::Malformed);
        }
        Ok(Self {
            buffer,
            size: bytes.len(),
            consumed: false,
        })
    }

    fn header(&self) -> Header {
        Header::read(self.buffer.bytes()).unwrap_or_else(unreachable_header)
    }

    fn set_header(&mut self, header: &Header) {
        header.write(self.buffer.bytes_mut());
    }

    fn locate(&self, index: usize) -> Option<(usize, u8)> {
        descriptors(&self.buffer.bytes()[..self.size]).nth(index)
    }

    /// The message's id.
    #[must_use]
    pub fn id(&self) -> MessageId {
        MessageId(self.header().id)
    }

    /// Address the message. A reply right is moved into it with the disposition it arrived as.
    #[must_use]
    pub fn to(mut self, destination: Destination<'_>) -> Self {
        let mut header = self.header();
        header.bits &= !0xff;
        match destination {
            Destination::Reply(right) => {
                header.bits |= match &right {
                    ReplyRight::Send(_) => MACH_MSG_TYPE_MOVE_SEND,
                    ReplyRight::Once(_) => MACH_MSG_TYPE_MOVE_SEND_ONCE,
                };
                header.remote = right.into_raw().0;
            }
            Destination::Send(right) => {
                header.bits |= MACH_MSG_TYPE_COPY_SEND;
                header.remote = right.name().0;
            }
        }
        self.set_header(&header);
        self
    }

    /// Name a reply port in the message, as a client does: a send-once right made from `port` (`make_once`) or a send
    /// right made from it. The message makes the right when it is sent.
    #[must_use]
    pub fn reply_to(mut self, port: &ReceiveRight, make_once: bool) -> Self {
        let mut header = self.header();
        header.bits &= !0xff00;
        header.bits |= (if make_once {
            mach2::message::MACH_MSG_TYPE_MAKE_SEND_ONCE
        } else {
            MACH_MSG_TYPE_MAKE_SEND
        }) << 8;
        header.local = port.name().0;
        self.set_header(&header);
        self
    }

    fn port_slot(&mut self, index: usize) -> Result<usize, MachError> {
        match self.locate(index) {
            Some((at, KIND_PORT)) => Ok(at),
            _ => Err(MachError::NoDescriptor),
        }
    }

    /// Name `name` in the port descriptor at `at`.
    fn write_port(&mut self, at: usize, name: PortName, disposition: u32) {
        PortDescriptor::update(&mut self.buffer.bytes_mut()[at..], |port| {
            port.name = name.0;
            port.disposition = disposition as u8;
        });
    }

    /// Descriptor `index` moves `right` to the receiver, which takes the reference this value owns until the send.
    ///
    /// # Errors
    ///
    /// Returns [`MachError::NoDescriptor`] if `index` is not a port descriptor. The right is released then.
    pub fn move_right(&mut self, index: usize, right: SendRight) -> Result<(), MachError> {
        let at = self.port_slot(index)?;
        let name = right.into_raw();
        self.write_port(at, name, MACH_MSG_TYPE_MOVE_SEND);
        Ok(())
    }

    /// Descriptor `index` moves a send-once right.
    ///
    /// # Errors
    ///
    /// Returns [`MachError::NoDescriptor`] if `index` is not a port descriptor. The right is released then.
    pub fn move_once(&mut self, index: usize, right: SendOnceRight) -> Result<(), MachError> {
        let at = self.port_slot(index)?;
        let name = right.into_raw();
        self.write_port(at, name, MACH_MSG_TYPE_MOVE_SEND_ONCE);
        Ok(())
    }

    /// Descriptor `index` sends a copy of `right`, which the caller keeps. The right must outlive the send.
    ///
    /// # Errors
    ///
    /// Returns [`MachError::NoDescriptor`] if `index` is not a port descriptor.
    pub fn copy_right(&mut self, index: usize, right: &SendRight) -> Result<(), MachError> {
        let at = self.port_slot(index)?;
        self.write_port(at, right.name(), MACH_MSG_TYPE_COPY_SEND);
        Ok(())
    }

    /// Descriptor `index` makes a send right from the receive right `port` when the message is sent. The receive right
    /// must outlive the send.
    ///
    /// # Errors
    ///
    /// Returns [`MachError::NoDescriptor`] if `index` is not a port descriptor.
    pub fn make_send(&mut self, index: usize, port: &ReceiveRight) -> Result<(), MachError> {
        let at = self.port_slot(index)?;
        self.write_port(at, port.name(), MACH_MSG_TYPE_MAKE_SEND);
        Ok(())
    }

    /// Descriptor `index` makes a send-once right from the receive right `port` when the message is sent, which the
    /// receiver sees as a moved send-once right. The receive right must outlive the send.
    ///
    /// # Errors
    ///
    /// Returns [`MachError::NoDescriptor`] if `index` is not a port descriptor.
    pub fn make_send_once(&mut self, index: usize, port: &ReceiveRight) -> Result<(), MachError> {
        let at = self.port_slot(index)?;
        self.write_port(at, port.name(), MACH_MSG_TYPE_MAKE_SEND_ONCE);
        Ok(())
    }

    /// Descriptor `index` moves a receive right. Only for tests of a receiver that refuses them.
    ///
    /// # Errors
    ///
    /// Returns [`MachError::NoDescriptor`] if `index` is not a port descriptor. The right is released then.
    pub fn move_receive(&mut self, index: usize, right: ReceiveRight) -> Result<(), MachError> {
        let at = self.port_slot(index)?;
        let name = right.into_raw();
        self.write_port(at, name, MACH_MSG_TYPE_MOVE_RECEIVE);
        Ok(())
    }

    /// Descriptor `index` is an out-of-line array of copies of `rights`, a descriptor kind the relay does not carry.
    /// Only for tests of a receiver that refuses it. The array is a fresh region this message owns until it is sent.
    ///
    /// # Errors
    ///
    /// Returns [`MachError::NoDescriptor`] if `index` is not an out-of-line-ports descriptor, and the kernel's error if
    /// the array cannot be allocated.
    pub fn ool_ports(&mut self, index: usize, rights: &[&SendRight]) -> Result<(), MachError> {
        let at = match self.locate(index) {
            Some((at, KIND_OOL_PORTS)) => at,
            _ => return Err(MachError::NoDescriptor),
        };
        let names: Vec<u8> = rights
            .iter()
            .flat_map(|right| right.name().0.to_ne_bytes())
            .collect();
        let count = u32::try_from(rights.len()).map_err(|_| MachError::Malformed)?;
        let address = if names.is_empty() {
            0
        } else {
            allocate_region(&names)?
        };
        let slot = &mut self.buffer.bytes_mut()[at..];
        OolPortsDescriptor::update(slot, |array| {
            array.address = address;
            // The kernel unmaps the array from this task when it takes the message.
            array.deallocate = 1;
            array.copy = MACH_MSG_PHYSICAL_COPY as u8;
            array.disposition = MACH_MSG_TYPE_COPY_SEND as u8;
            array.count = count;
        });
        Ok(())
    }

    /// Descriptor `index` carries `bytes` out of line, in a fresh region this message owns until it is sent.
    ///
    /// # Errors
    ///
    /// Returns [`MachError::NoDescriptor`] if `index` is not an out-of-line descriptor, [`MachError::Malformed`] if the
    /// bytes are longer than a descriptor can say, and the kernel's error if the region cannot be allocated.
    pub fn region(&mut self, index: usize, bytes: &[u8]) -> Result<(), MachError> {
        let at = match self.locate(index) {
            Some((at, KIND_OOL)) => at,
            _ => return Err(MachError::NoDescriptor),
        };
        let size = u32::try_from(bytes.len()).map_err(|_| MachError::Malformed)?;
        let address = if bytes.is_empty() {
            // `mach_vm_allocate` of nothing fails under Darling. The kernel gives a zero-length descriptor address 0.
            0
        } else {
            allocate_region(bytes)?
        };
        let slot = &mut self.buffer.bytes_mut()[at..];
        OolDescriptor::update(slot, |ool| {
            ool.address = address;
            // The kernel unmaps the region from this task when it takes the message.
            ool.deallocate = 1;
            ool.copy = MACH_MSG_PHYSICAL_COPY as u8;
            ool.size = size;
        });
        Ok(())
    }

    /// Descriptor `index` carries `bytes` in a volatile region, a descriptor kind the relay does not carry. Only for tests
    /// of a receiver that refuses it.
    ///
    /// # Errors
    ///
    /// As [`OutgoingMessage::region`].
    pub fn volatile_region(&mut self, index: usize, bytes: &[u8]) -> Result<(), MachError> {
        self.region(index, bytes)?;
        let (at, _) = self.locate(index).ok_or(MachError::NoDescriptor)?;
        let slot = &mut self.buffer.bytes_mut()[at..];
        OolDescriptor::update(slot, |ool| ool.kind = KIND_OOL_VOLATILE);
        Ok(())
    }

    /// Send the message, waiting at most `timeout` for room in the destination's queue (zero: not at all).
    ///
    /// On success the kernel has consumed everything the message carried. On any failure the message is destroyed as the
    /// kernel left it, which releases every right and region still in it, including the destination right if it was a
    /// reply right: nothing leaks, and the error is returned.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error. [`MachError::is_send_timeout`] says the destination's queue was full.
    pub fn send(mut self, timeout: Duration) -> Result<(), MachError> {
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        let size = u32::try_from(self.size).map_err(|_| MachError::Malformed)?;
        // SAFETY: the buffer holds `size` bytes of message, aligned, built by this module with descriptors that name
        // rights and regions this value owns. The kernel reads it and may rewrite it on failure, within `size` bytes.
        let code = unsafe {
            mach_msg(
                self.buffer.header(),
                MACH_SEND_MSG | MACH_SEND_TIMEOUT,
                size,
                0,
                0,
                millis,
                0,
            )
        };
        if code == 0 {
            self.consumed = true;
            Ok(())
        } else {
            // `Drop` destroys the buffer as the kernel left it.
            Err(MachError::Message {
                call: "mach_msg(send)",
                code: MsgReturn(code.cast_unsigned()),
            })
        }
    }
}

impl Drop for OutgoingMessage {
    fn drop(&mut self) {
        if !self.consumed {
            self.buffer.destroy();
        }
    }
}

fn allocate_region(bytes: &[u8]) -> Result<u64, MachError> {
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

/// Send a whole message from bytes without owning anything it names: only for messages that carry no moved right or
/// region, with a destination the caller keeps ([`try_wake`](super::try_wake)).
pub(super) fn send_raw(message: &[u8], timeout: Duration) -> Result<(), MachError> {
    let header = Header::read(message).ok_or(MachError::Malformed)?;
    if header.size as usize != message.len() || header.bits & COMPLEX != 0 {
        return Err(MachError::Malformed);
    }
    let mut buffer = Buffer::new(message.len());
    buffer.bytes_mut()[..message.len()].copy_from_slice(message);
    let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: the buffer holds `size` bytes of a simple message that moves nothing, aligned, and is not used after.
    let code = unsafe {
        mach_msg(
            buffer.header(),
            MACH_SEND_MSG | MACH_SEND_TIMEOUT,
            header.size,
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

#[cfg(test)]
mod tests {
    use zerocopy::IntoBytes;

    use super::*;
    use crate::mach::{Access, MemoryObject, is_mapped, receive_id, try_wake};

    /// A bare message of `size` bytes: header only, then `payload`.
    fn simple(id: i32, payload: &[u8]) -> Vec<u8> {
        let header = Header {
            bits: 0,
            size: (HEADER_LEN + payload.len()) as u32,
            remote: 0,
            local: 0,
            voucher: 0,
            id,
        };
        let mut bytes = header.as_bytes().to_vec();
        bytes.extend_from_slice(payload);
        bytes
    }

    /// A complex message with `ports` port descriptors then `regions` out-of-line ones.
    fn complex(id: i32, ports: usize, regions: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(ports as u32 + regions as u32).to_ne_bytes());
        for _ in 0..ports {
            let mut descriptor = [0u8; PORT_DESCRIPTOR_LEN];
            descriptor[11] = KIND_PORT;
            bytes.extend_from_slice(&descriptor);
        }
        for _ in 0..regions {
            let mut descriptor = [0u8; OOL_DESCRIPTOR_LEN];
            descriptor[11] = KIND_OOL;
            bytes.extend_from_slice(&descriptor);
        }
        let mut message = simple(id, &bytes);
        let bits = COMPLEX.to_ne_bytes();
        message[..4].copy_from_slice(&bits);
        message
    }

    fn queue() -> (ReceiveRight, SendRight) {
        let receive = ReceiveRight::allocate().unwrap();
        let send = receive.make_send().unwrap();
        (receive, send)
    }

    #[test]
    fn a_message_round_trips_with_its_sender_pid_and_a_second_receive_times_out() {
        let _serial = crate::mach::exclusive();
        let (receive, send) = queue();
        OutgoingMessage::from_bytes(&simple(0x1234, &[1, 2, 3, 4]))
            .unwrap()
            .to(Destination::Send(&send))
            .send(Duration::from_secs(1))
            .unwrap();
        let message = super::receive(&receive, Some(Duration::from_secs(1))).unwrap();
        assert_eq!(
            (message.id(), message.pid()),
            (MessageId(0x1234), Pid::current())
        );
        assert_eq!(&message.bytes()[HEADER_LEN..], &[1, 2, 3, 4]);
        assert!(matches!(
            super::receive(&receive, Some(Duration::from_millis(10))),
            Err(MachError::TimedOut)
        ));
    }

    #[test]
    fn a_message_larger_than_the_first_buffer_is_received_whole() {
        let _serial = crate::mach::exclusive();
        let (receive, send) = queue();
        let payload = vec![0xab; FIRST_RECEIVE * 3];
        OutgoingMessage::from_bytes(&simple(7, &payload))
            .unwrap()
            .to(Destination::Send(&send))
            .send(Duration::from_secs(1))
            .unwrap();
        let message = super::receive(&receive, Some(Duration::from_secs(1))).unwrap();
        assert_eq!(message.bytes().len(), HEADER_LEN + payload.len());
        assert!(
            message.bytes()[HEADER_LEN..]
                .iter()
                .all(|&byte| byte == 0xab)
        );
    }

    #[test]
    fn a_port_set_delivers_its_members_messages() {
        let _serial = crate::mach::exclusive();
        let set = crate::mach::PortSet::allocate().unwrap();
        let (receive, send) = queue();
        set.add(&receive).unwrap();
        OutgoingMessage::from_bytes(&simple(9, &[]))
            .unwrap()
            .to(Destination::Send(&send))
            .send(Duration::from_secs(1))
            .unwrap();
        let message = super::receive(&set, Some(Duration::from_secs(1))).unwrap();
        assert_eq!(message.bytes().len(), HEADER_LEN);
    }

    #[test]
    fn try_wake_and_receive_id_work_on_raw_names() {
        let _serial = crate::mach::exclusive();
        let (receive, send) = queue();
        assert!(try_wake(send.name(), MessageId(55)).is_ok());
        assert_eq!(receive_id(receive.name()), Some(MessageId(55)));
        assert_eq!(receive_id(receive.name()), None);
    }

    #[test]
    fn a_wake_says_whether_the_queue_was_full_or_the_port_dead() {
        let _serial = crate::mach::exclusive();
        let (receive, send) = queue();
        assert!(try_wake(send.name(), MessageId(0)).is_ok());
        // The queue holds five messages; the sixth does not fit and does not wait.
        let mut full = None;
        for _ in 0..16 {
            if let Err(error) = try_wake(send.name(), MessageId(0)) {
                full = Some(error);
                break;
            }
        }
        let full = full.expect("a queue fills up");
        assert!(full.is_send_timeout() && !full.is_dead_destination());
        drop(receive);
        let dead = try_wake(send.name(), MessageId(0)).unwrap_err();
        assert!(dead.is_dead_destination() && !dead.is_send_timeout());
    }

    #[test]
    fn what_is_taken_out_is_owned_once_and_not_released_by_the_message() {
        let _serial = crate::mach::exclusive();
        let (receive, send) = queue();
        let (kept, kept_send) = queue();
        let mut message = OutgoingMessage::from_bytes(&complex(5, 1, 1))
            .unwrap()
            .to(Destination::Send(&send));
        message.move_right(0, kept_send).unwrap();
        message.region(1, b"hello region").unwrap();
        message.send(Duration::from_secs(1)).unwrap();
        let mut message = super::receive(&receive, Some(Duration::from_secs(1))).unwrap();
        let Descriptor::Send(right) = message.take_descriptor(0).unwrap() else {
            panic!("expected a send right");
        };
        let Descriptor::Region(region) = message.take_descriptor(1).unwrap() else {
            panic!("expected a region");
        };
        // Taken twice is not possible: the slot is a port descriptor naming nothing, and an empty region.
        assert!(matches!(
            message.take_descriptor(0).unwrap(),
            Descriptor::NoPort
        ));
        assert!(matches!(
            message.take_descriptor(1).unwrap(),
            Descriptor::NoPort
        ));
        drop(message);
        // The right still works after the message is gone: it was taken, not destroyed with the message.
        assert_eq!(region.to_vec(), b"hello region");
        OutgoingMessage::from_bytes(&simple(1, &[]))
            .unwrap()
            .to(Destination::Send(&right))
            .send(Duration::from_secs(1))
            .unwrap();
        assert_eq!(
            super::receive(&kept, Some(Duration::from_secs(1)))
                .unwrap()
                .id(),
            MessageId(1)
        );
    }

    #[test]
    fn a_reply_right_is_taken_and_a_dropped_send_once_right_wakes_its_port() {
        let _serial = crate::mach::exclusive();
        let client = ReceiveRight::allocate().unwrap();
        let (server, server_send) = queue();
        OutgoingMessage::from_bytes(&simple(100, &[]))
            .unwrap()
            .to(Destination::Send(&server_send))
            .reply_to(&client, true)
            .send(Duration::from_secs(1))
            .unwrap();
        let mut message = super::receive(&server, Some(Duration::from_secs(1))).unwrap();
        let reply = message.take_reply().expect("a reply right");
        assert!(matches!(reply, ReplyRight::Once(_)));
        assert!(message.take_reply().is_none(), "the slot was cleared");
        drop(message);
        // Dropped unanswered, the send-once right makes the kernel tell the client's port (id 71 is the send-once
        // notification).
        drop(reply);
        let notification = super::receive(&client, Some(Duration::from_secs(1))).unwrap();
        assert_eq!(notification.id(), MessageId(71));
    }

    #[test]
    fn a_zero_length_region_is_no_region_and_makes_no_call() {
        let _serial = crate::mach::exclusive();
        let (receive, send) = queue();
        let mut message = OutgoingMessage::from_bytes(&complex(5, 0, 1))
            .unwrap()
            .to(Destination::Send(&send));
        message.region(0, &[]).unwrap();
        message.send(Duration::from_secs(1)).unwrap();
        let mut message = super::receive(&receive, Some(Duration::from_secs(1))).unwrap();
        assert!(matches!(
            message.take_descriptor(0).unwrap(),
            Descriptor::NoPort
        ));
    }

    #[test]
    fn a_memory_entry_travels_as_a_right_and_both_access_levels_map_as_asked() {
        let _serial = crate::mach::exclusive();
        let (receive, send) = queue();
        let object = MemoryObject::create(100).unwrap();
        let mut message = OutgoingMessage::from_bytes(&complex(5, 1, 0))
            .unwrap()
            .to(Destination::Send(&send));
        message
            .move_right(0, object.client_entry(Access::ReadOnly).unwrap())
            .unwrap();
        message.send(Duration::from_secs(1)).unwrap();
        let mut message = super::receive(&receive, Some(Duration::from_secs(1))).unwrap();
        let Descriptor::Send(entry) = message.take_descriptor(0).unwrap() else {
            panic!("expected the entry");
        };
        assert!(crate::mach::Mapping::map(&entry, object.size(), true).is_err());
        assert!(crate::mach::Mapping::map(&entry, object.size(), false).is_ok());
    }

    #[test]
    fn a_malformed_outgoing_message_is_refused() {
        let _serial = crate::mach::exclusive();
        assert!(matches!(
            OutgoingMessage::from_bytes(&[0; 10]),
            Err(MachError::Malformed)
        ));
        let mut bytes = simple(1, &[]);
        bytes[4..8].copy_from_slice(&99u32.to_ne_bytes());
        assert!(matches!(
            OutgoingMessage::from_bytes(&bytes),
            Err(MachError::Malformed)
        ));
    }

    /// A complex message with one descriptor of each of these kinds. Every other byte of them is set.
    fn odd_descriptors(kinds: &[u8]) -> Vec<u8> {
        let mut bytes = (kinds.len() as u32).to_ne_bytes().to_vec();
        for &kind in kinds {
            let mut descriptor = match kind {
                KIND_PORT => vec![0xee; PORT_DESCRIPTOR_LEN],
                _ => vec![0xee; OOL_DESCRIPTOR_LEN],
            };
            descriptor[11] = kind;
            bytes.extend_from_slice(&descriptor);
        }
        let mut message = simple(5, &bytes);
        message[..4].copy_from_slice(&COMPLEX.to_ne_bytes());
        message
    }

    #[test]
    fn a_write_to_a_descriptor_leaves_its_other_bytes() {
        let _serial = crate::mach::exclusive();
        let (receive, send) = queue();
        let bytes = odd_descriptors(&[KIND_PORT, KIND_OOL, KIND_OOL_PORTS, KIND_OOL]);
        let mut message = OutgoingMessage::from_bytes(&bytes).unwrap();
        let mut expected = bytes;
        // Blank: a null port with `MACH_MSG_TYPE_COPY_SEND`, and regions of no bytes at address 0.
        expected[28..32].fill(0);
        expected[38] = 19;
        for at in [40, 56, 72] {
            expected[at..at + 8].fill(0);
            expected[at + 12..at + 16].fill(0);
        }
        assert_eq!(&message.buffer.bytes()[..message.size], expected);

        let address = |message: &OutgoingMessage, at: usize| -> [u8; 8] {
            message.buffer.bytes()[at..at + 8].try_into().unwrap()
        };
        message.region(1, b"hello").unwrap();
        message.ool_ports(2, &[&send, &send, &send]).unwrap();
        message.volatile_region(3, b"abc").unwrap();
        // Deallocate and `MACH_MSG_PHYSICAL_COPY`, then the disposition of an array of ports, and the size or count.
        for (at, rest) in [
            (40, [1, 0, 0xee, KIND_OOL, 5, 0, 0, 0]),
            (56, [1, 0, 19, KIND_OOL_PORTS, 3, 0, 0, 0]),
            (72, [1, 0, 0xee, KIND_OOL_VOLATILE, 3, 0, 0, 0]),
        ] {
            assert_ne!(address(&message, at), [0; 8]);
            expected[at..at + 8].copy_from_slice(&address(&message, at));
            expected[at + 8..at + 16].copy_from_slice(&rest);
        }
        assert_eq!(&message.buffer.bytes()[..message.size], expected);

        let mut check = |message: &OutgoingMessage, name: PortName, disposition: u8| {
            expected[28..32].copy_from_slice(&name.0.to_ne_bytes());
            expected[38] = disposition;
            assert_eq!(&message.buffer.bytes()[..message.size], expected);
        };
        message.make_send(0, &receive).unwrap();
        check(&message, receive.name(), 20);
        message.make_send_once(0, &receive).unwrap();
        check(&message, receive.name(), 21);
        message.copy_right(0, &send).unwrap();
        check(&message, send.name(), 19);
        let name = send.name();
        message.move_right(0, send).unwrap();
        check(&message, name, 17);
    }

    #[test]
    fn every_kind_of_descriptor_is_read_and_only_what_is_taken_is_cleared() {
        let _serial = crate::mach::exclusive();
        let (receive, send) = queue();
        let (_kept, moved) = queue();
        let once = ReceiveRight::allocate().unwrap();
        let bytes = odd_descriptors(&[
            KIND_PORT,
            KIND_PORT,
            KIND_PORT,
            KIND_PORT,
            KIND_OOL,
            KIND_OOL,
            KIND_OOL_PORTS,
        ]);
        let mut message = OutgoingMessage::from_bytes(&bytes)
            .unwrap()
            .to(Destination::Send(&send));
        message.move_right(0, moved).unwrap();
        message.make_send_once(1, &once).unwrap();
        message
            .move_receive(2, ReceiveRight::allocate().unwrap())
            .unwrap();
        message.region(4, b"hello").unwrap();
        message.volatile_region(5, b"abc").unwrap();
        message.ool_ports(6, &[&send]).unwrap();
        message.send(Duration::from_secs(1)).unwrap();
        let mut message = super::receive(&receive, Some(Duration::from_secs(1))).unwrap();
        let port = |right| Ok(DescriptorKind::Port { right });
        for (index, kind) in [
            port(RightKind::Send),
            port(RightKind::SendOnce),
            port(RightKind::Receive),
            Ok(DescriptorKind::NoPort),
            Ok(DescriptorKind::Region { size: 5 }),
            Ok(DescriptorKind::Unsupported(KIND_OOL_VOLATILE)),
            Ok(DescriptorKind::Unsupported(KIND_OOL_PORTS)),
            Err(MachError::NoDescriptor),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(message.descriptor_kind(index), kind, "descriptor {index}");
        }
        let mut expected = message.bytes().to_vec();
        let taken: Vec<_> = (0..5)
            .map(|index| message.take_descriptor(index).unwrap())
            .collect();
        assert!(matches!(
            &taken[..],
            [
                Descriptor::Send(_),
                Descriptor::SendOnce(_),
                Descriptor::Receive(_),
                Descriptor::NoPort,
                Descriptor::Region(_)
            ]
        ));
        for index in [5, 6] {
            assert_eq!(
                message.take_descriptor(index).unwrap_err(),
                MachError::NoDescriptor
            );
        }
        for at in [28, 40, 52] {
            expected[at..at + 4].fill(0);
        }
        expected[76..84].fill(0);
        expected[88..92].fill(0);
        assert_eq!(message.bytes(), expected);
    }

    #[test]
    fn descriptors_are_found_up_to_a_cut_off_or_unknown_one() {
        let found = |message: &[u8]| descriptors(message).collect::<Vec<_>>();
        let mut message = odd_descriptors(&[KIND_PORT, KIND_GUARDED, KIND_OOL]);
        let all = [(28, KIND_PORT), (40, KIND_GUARDED), (56, KIND_OOL)];
        assert_eq!(found(&message), all);
        // One is found if its kind byte is there.
        assert_eq!(found(&message[..68]), all);
        assert_eq!(found(&message[..67]), all[..2]);
        assert_eq!(found(&message[..27]), []);
        assert_eq!(found(&message[..3]), []);
        message[51] = 9;
        assert_eq!(found(&message), [(28, KIND_PORT), (40, 9)]);
        message[3] = 0;
        assert_eq!(found(&message), []);
    }

    #[test]
    fn a_port_with_a_disposition_no_received_message_has_is_refused() {
        let _serial = crate::mach::exclusive();
        for (name, kind) in [
            (0u32, Ok(DescriptorKind::NoPort)),
            (PORT_DEAD, Ok(DescriptorKind::NoPort)),
            (0x1234, Err(MachError::BadDisposition)),
        ] {
            let mut bytes = odd_descriptors(&[KIND_PORT]);
            bytes[28..32].copy_from_slice(&name.to_ne_bytes());
            let mut buffer = Buffer::new(bytes.len());
            buffer.bytes_mut()[..bytes.len()].copy_from_slice(&bytes);
            // Nothing is released with it: 0xee is no disposition.
            let message = ReceivedMessage {
                buffer,
                size: bytes.len(),
                pid: Pid(0),
            };
            assert_eq!(message.descriptor_kind(0), kind);
        }
    }

    /// A real send right and a real mapped region, for the bytes of a message that has to be refused.
    struct Named {
        _receive: ReceiveRight,
        right: SendRight,
        region: Region,
    }

    impl Named {
        const CONTENTS: &[u8] = b"still here";

        fn new() -> Self {
            let (receive, right) = queue();
            Self {
                _receive: receive,
                right,
                region: Region {
                    address: allocate_region(Self::CONTENTS).unwrap(),
                    size: Self::CONTENTS.len(),
                },
            }
        }

        /// A port descriptor that moves the right.
        fn port(&self) -> Vec<u8> {
            let mut descriptor = vec![0; PORT_DESCRIPTOR_LEN];
            descriptor[..4].copy_from_slice(&self.right.name().0.to_ne_bytes());
            descriptor[10] = MACH_MSG_TYPE_MOVE_SEND as u8;
            descriptor[11] = KIND_PORT;
            descriptor
        }

        /// A descriptor of this kind that moves the region.
        fn region(&self, kind: u8) -> Vec<u8> {
            let mut descriptor = self.region.address.to_ne_bytes().to_vec();
            descriptor.extend_from_slice(&[1, 0, 0, kind]);
            descriptor.extend_from_slice(&(self.region.size as u32).to_ne_bytes());
            descriptor
        }

        /// A complex message that moves the right as its remote port too, with this after its header.
        fn message(&self, body: &[u8]) -> Vec<u8> {
            let mut message = simple(5, body);
            message[..4].copy_from_slice(&(COMPLEX | MACH_MSG_TYPE_MOVE_SEND).to_ne_bytes());
            message[8..12].copy_from_slice(&self.right.name().0.to_ne_bytes());
            message
        }

        /// `from_bytes` refuses the message with this after its header, and releases neither the right nor the region.
        fn assert_refused(&self, body: &[u8]) {
            let error = OutgoingMessage::from_bytes(&self.message(body)).err();
            assert_eq!(error, Some(MachError::Malformed), "{body:?}");
            // The right has one reference: with that released there is nothing to make a second one from.
            assert!(self.right.clone_right().is_ok(), "{body:?}");
            assert!(is_mapped(self.region.address), "{body:?}");
            assert_eq!(self.region.to_vec(), Self::CONTENTS);
        }
    }

    #[test]
    fn a_message_with_an_unsupported_kind_is_refused_and_releases_nothing() {
        let _serial = crate::mach::exclusive();
        let named = Named::new();
        for kind in [KIND_OOL_VOLATILE, KIND_GUARDED, KIND_GUARDED_OOL, 9] {
            let body = [
                4u32.to_ne_bytes().to_vec(),
                named.port(),
                named.region(KIND_OOL),
                named.region(kind),
                named.port(),
            ];
            named.assert_refused(&body.concat());
        }
    }

    #[test]
    fn a_message_with_too_large_a_count_is_refused_and_releases_nothing() {
        let _serial = crate::mach::exclusive();
        let named = Named::new();
        for count in [3, u32::MAX] {
            let body = [
                count.to_ne_bytes().to_vec(),
                named.port(),
                named.region(KIND_OOL),
            ];
            named.assert_refused(&body.concat());
        }
        named.assert_refused(&1u32.to_ne_bytes());
    }

    #[test]
    fn a_message_with_a_cut_off_descriptor_is_refused_and_releases_nothing() {
        let _serial = crate::mach::exclusive();
        let named = Named::new();
        for (first, last) in [
            (named.region(KIND_OOL), named.port()),
            (named.port(), named.region(KIND_OOL)),
            (named.port(), named.region(KIND_OOL_PORTS)),
        ] {
            for len in (1..last.len()).rev() {
                let body = [&2u32.to_ne_bytes(), &first[..], &last[..len]];
                named.assert_refused(&body.concat());
            }
        }
    }

    #[test]
    fn a_complex_message_without_a_count_is_refused_and_releases_nothing() {
        let _serial = crate::mach::exclusive();
        let named = Named::new();
        for len in 0..4 {
            named.assert_refused(&1u32.to_ne_bytes()[..len]);
        }
    }
}
