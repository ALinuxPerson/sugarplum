//! Mach message layouts as the relay forwards them, and MIG's error reply.
//!
//! A forwarded request or reply is a payload: the Mach message from its header to the end of its body,
//! then a blob with the contents of its out-of-line regions. The layout is that of x86_64 Mach messages,
//! little-endian, so a message can be read without the relay having decoded it:
//!
//! - **Header** (24 bytes): `msgh_bits`, `msgh_size` (the length of the message part, without blob and
//!   trailer), the remote, local and voucher port fields, `msgh_id`. The three port fields are zero on the
//!   wire in both directions: the relay knows the real ports.
//! - **Body** of a complex message ([`Bits::COMPLEX`]): a descriptor count, then the descriptors. A port
//!   descriptor (12 bytes) holds a [`PortHandle`] instead of a port name. An out-of-line descriptor (16
//!   bytes) holds the *offset* of its bytes in the blob instead of an address.
//! - **Inline data** after the descriptors up to `msgh_size`: the NDR record and the arguments.
//!
//! Region addresses are bare integers where a message is as the kernel delivers or takes it: that is Apple's
//! ABI, and only [`encode_request`], [`decode_reply`], [`Delivery`] and [`address_reply`]
//! handle such messages. The relay (`sugarplum-mach-relay`) owns the rights and regions they name.

use bitflags::bitflags;
use num_enum::{IntoPrimitive, TryFromPrimitive};
use sugarplum_models::{MessageId, PortHandle, PortName, ReturnCode};
use zerocopy::little_endian::{I32, U16, U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

bitflags! {
    /// A message's `msgh_bits`. The bits below the flags hold the dispositions of the header's ports, which
    /// are kept as received.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Bits: u32 {
        /// The message has descriptors.
        const COMPLEX = 0x8000_0000;
    }
}

/// How a message names a port right: `mach_msg_type_name_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoPrimitive, TryFromPrimitive)]
#[repr(u8)]
pub enum Disposition {
    /// `MACH_MSG_TYPE_MOVE_RECEIVE`.
    MoveReceive = 16,
    /// `MACH_MSG_TYPE_MOVE_SEND`, which a receiver sees for a send right.
    MoveSend = 17,
    /// `MACH_MSG_TYPE_MOVE_SEND_ONCE`, which a receiver sees for a reply port.
    MoveSendOnce = 18,
    /// `MACH_MSG_TYPE_COPY_SEND`.
    CopySend = 19,
    /// `MACH_MSG_TYPE_MAKE_SEND`.
    MakeSend = 20,
    /// `MACH_MSG_TYPE_MAKE_SEND_ONCE`.
    MakeSendOnce = 21,
}

/// How an out-of-line region is copied: `mach_msg_copy_options_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoPrimitive, TryFromPrimitive)]
#[repr(u8)]
pub enum CopyOption {
    /// `MACH_MSG_PHYSICAL_COPY`.
    Physical = 0,
    /// `MACH_MSG_VIRTUAL_COPY`.
    Virtual = 1,
    /// `MACH_MSG_OVERWRITE`.
    Overwrite = 2,
    /// `MACH_MSG_ALLOCATE`.
    Allocate = 3,
    /// `MACH_MSG_KALLOC_COPY_T`.
    KallocCopy = 4,
}

/// The error codes a MIG server stub replies with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error, IntoPrimitive, TryFromPrimitive)]
#[repr(i32)]
pub enum MigError {
    /// `MIG_TYPE_ERROR`: a descriptor of the wrong kind, disposition or size.
    #[error("a descriptor of the wrong kind, disposition or size (MIG_TYPE_ERROR)")]
    TypeError = -300,
    /// `MIG_BAD_ID`: a message id the server does not serve.
    #[error("no routine with this id (MIG_BAD_ID)")]
    BadId = -303,
    /// `MIG_BAD_ARGUMENTS`: a request of the wrong size or shape.
    #[error("arguments of the wrong size or shape (MIG_BAD_ARGUMENTS)")]
    BadArguments = -304,
    /// `kCGErrorFailure` (1000): a window request that fails for the window or its region, not for its shape.
    #[error("the request failed (kCGErrorFailure)")]
    CgFailure = 1000,
    /// `kCGErrorIllegalArgument` (1001): an argument the routine does not take, such as a backing type.
    #[error("an argument the routine does not take (kCGErrorIllegalArgument)")]
    CgIllegalArgument = 1001,
    /// `MIG_SERVER_DIED`: the server cannot be reached.
    #[error("the server cannot be reached (MIG_SERVER_DIED)")]
    ServerDied = -308,
}

impl From<MigError> for ReturnCode {
    fn from(error: MigError) -> Self {
        Self(error.into())
    }
}

/// Why a message cannot be read or built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MessageError {
    /// The bytes end before the message does.
    #[error("message is truncated")]
    Truncated,
    /// `msgh_size` is smaller than the header and body it must hold, or larger than the bytes.
    #[error("message size {0} does not fit")]
    Size(u32),
    /// A descriptor of a kind the relay does not carry.
    #[error("unsupported descriptor type {0}")]
    Descriptor(u8),
    /// A port descriptor with a disposition that is not a `mach_msg_type_name_t`.
    #[error("unknown port disposition {0}")]
    Disposition(u8),
    /// An out-of-line descriptor with a copy option that is not a `mach_msg_copy_options_t`.
    #[error("unknown copy option {0}")]
    CopyOption(u8),
    /// An out-of-line region outside the blob.
    #[error("out-of-line region at {offset} of {len} bytes is outside the blob of {blob}")]
    Region {
        /// Where it starts.
        offset: u64,
        /// How long it is.
        len: u32,
        /// How long the blob is.
        blob: usize,
    },
    /// The relay could not turn a handle into a port.
    #[error("unknown port handle {0}")]
    Handle(PortHandle),
    /// The relay could not allocate memory for an out-of-line region.
    #[error("out-of-line memory is unavailable")]
    Memory,
}

/// `NDR_record_t`: how the sender represents integers, characters and floats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub struct NdrRecord {
    mig_version: u8,
    interface_version: u8,
    reserved1: u8,
    mig_encoding: u8,
    integer_representation: u8,
    character_representation: u8,
    float_representation: u8,
    reserved2: u8,
}

const _: () = assert!(size_of::<NdrRecord>() == 8);

impl NdrRecord {
    /// The record of a little-endian MIG message: version 0, integer representation 1, the rest zero.
    pub const LITTLE_ENDIAN: Self = Self {
        mig_version: 0,
        interface_version: 0,
        reserved1: 0,
        mig_encoding: 0,
        integer_representation: 1,
        character_representation: 0,
        float_representation: 0,
        reserved2: 0,
    };
}

/// A message header as it is laid out, with the port fields.
#[derive(Clone, Copy, Debug, FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawHeader {
    bits: U32,
    size: U32,
    remote: U32,
    local: U32,
    voucher: U32,
    id: I32,
}

/// Bytes of a message header.
pub const HEADER_LEN: usize = size_of::<RawHeader>();
const _: () = assert!(HEADER_LEN == 24);

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawPort {
    name: U32,
    pad1: U32,
    pad2: U16,
    disposition: u8,
    kind: u8,
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawOol {
    address: U64,
    deallocate: u8,
    copy: u8,
    pad: u8,
    kind: u8,
    size: U32,
}

const PORT_LEN: usize = size_of::<RawPort>();
const OOL_LEN: usize = size_of::<RawOol>();
const _: () = assert!(PORT_LEN == 12 && OOL_LEN == 16);

/// A MIG error reply, `mig_reply_error_t`.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawErrorReply {
    header: RawHeader,
    ndr: NdrRecord,
    code: I32,
}

/// Bytes of a MIG error reply: header, NDR record and `RetCode`.
pub const ERROR_REPLY_LEN: usize = size_of::<RawErrorReply>();
const _: () = assert!(ERROR_REPLY_LEN == 36);

const KIND_PORT: u8 = 0;
const KIND_OOL: u8 = 1;
const KIND_OOL_VOLATILE: u8 = 3;

/// The part of a message header that survives the trip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// `msgh_bits`.
    pub bits: Bits,
    /// `msgh_size`, the length of the message without its blob.
    pub size: u32,
    /// `msgh_id`.
    pub id: MessageId,
}

impl Header {
    /// Whether the message has descriptors.
    #[must_use]
    pub const fn complex(&self) -> bool {
        self.bits.contains(Bits::COMPLEX)
    }
}

/// One descriptor of a complex message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Descriptor {
    /// A port right.
    Port {
        /// A relay handle, zero for `MACH_PORT_NULL`, or a reserved handle in a reply. In a message as the
        /// kernel delivers it, the port name.
        handle: PortHandle,
        /// How the right is named.
        disposition: Disposition,
    },
    /// An out-of-line memory region.
    Ool {
        /// Where its bytes start in the blob. In a message as the kernel delivers it, the address.
        offset: u64,
        /// How many bytes it has.
        size: u32,
        /// Whether the sender's copy goes away.
        deallocate: bool,
        /// The copy option, as sent.
        copy: CopyOption,
    },
}

/// A message read from a payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message<'a> {
    /// The header.
    pub header: Header,
    /// The descriptors, in order. Empty for a simple message.
    pub descriptors: Vec<Descriptor>,
    /// Everything after the descriptors up to `msgh_size`: the NDR record and the arguments.
    pub body: &'a [u8],
    /// The out-of-line bytes.
    pub blob: &'a [u8],
}

impl<'a> Message<'a> {
    /// Read the message at the start of `payload`; what follows it is the blob.
    ///
    /// # Errors
    ///
    /// Returns [`MessageError`] if the bytes are not a whole message.
    pub fn parse(payload: &'a [u8]) -> Result<Self, MessageError> {
        let (raw, _) = RawHeader::read_from_prefix(payload).map_err(|_| MessageError::Truncated)?;
        let size = raw.size.get();
        let message = payload
            .get(..size as usize)
            .ok_or(MessageError::Size(size))?;
        let header = Header {
            bits: Bits::from_bits_retain(raw.bits.get()),
            size,
            id: MessageId(raw.id.get()),
        };
        let mut at = HEADER_LEN;
        let mut descriptors = Vec::new();
        /// The descriptor at the start of `bytes`, and its length.
        fn descriptor(bytes: &[u8]) -> Result<(Descriptor, usize), MessageError> {
            let kind = *bytes.get(11).ok_or(MessageError::Truncated)?;
            match kind {
                KIND_PORT => {
                    let (port, _) =
                        RawPort::read_from_prefix(bytes).map_err(|_| MessageError::Truncated)?;
                    let disposition = Disposition::try_from(port.disposition)
                        .map_err(|_| MessageError::Disposition(port.disposition))?;
                    let handle = PortHandle(port.name.get());
                    Ok((
                        Descriptor::Port {
                            handle,
                            disposition,
                        },
                        PORT_LEN,
                    ))
                }
                KIND_OOL | KIND_OOL_VOLATILE => {
                    let (ool, _) =
                        RawOol::read_from_prefix(bytes).map_err(|_| MessageError::Truncated)?;
                    let copy = CopyOption::try_from(ool.copy)
                        .map_err(|_| MessageError::CopyOption(ool.copy))?;
                    let descriptor = Descriptor::Ool {
                        offset: ool.address.get(),
                        size: ool.size.get(),
                        deallocate: ool.deallocate != 0,
                        copy,
                    };
                    Ok((descriptor, OOL_LEN))
                }
                other => Err(MessageError::Descriptor(other)),
            }
        }
        if header.complex() {
            let (count, _) = message
                .get(at..)
                .and_then(|rest| U32::read_from_prefix(rest).ok())
                .ok_or(MessageError::Size(size))?;
            at += size_of::<U32>();
            for _ in 0..count.get() {
                let rest = message.get(at..).ok_or(MessageError::Size(size))?;
                let (descriptor, len) = descriptor(rest).map_err(|error| match error {
                    MessageError::Truncated => MessageError::Size(size),
                    other => other,
                })?;
                descriptors.push(descriptor);
                at += len;
            }
        }
        let body = message.get(at..).ok_or(MessageError::Size(size))?;
        Ok(Self {
            header,
            descriptors,
            body,
            blob: &payload[size as usize..],
        })
    }

    /// The bytes of the out-of-line descriptor at `index` among the descriptors, if that is one and it
    /// lies inside the blob.
    #[must_use]
    pub fn region(&self, index: usize) -> Option<&'a [u8]> {
        let Some(&Descriptor::Ool { offset, size, .. }) = self.descriptors.get(index) else {
            return None;
        };
        let start = usize::try_from(offset).ok()?;
        self.blob.get(start..start.checked_add(size as usize)?)
    }

    /// The handle of the port descriptor at `index`.
    #[must_use]
    pub fn port(&self, index: usize) -> Option<PortHandle> {
        match self.descriptors.get(index)? {
            &Descriptor::Port { handle, .. } => Some(handle),
            Descriptor::Ool { .. } => None,
        }
    }
}

/// What a message as the kernel delivers it says about where to answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Delivery {
    /// The message id.
    pub id: MessageId,
    /// The port the message was sent to, as a name in the receiving task.
    pub destination: PortName,
    /// The reply port's name, or zero if the sender gave none.
    pub reply_port: PortName,
    /// How the reply port's right arrived, or `None` if the bits name no valid disposition.
    pub reply_disposition: Option<Disposition>,
}

impl Delivery {
    /// Read the header of a message as the kernel delivers it.
    ///
    /// # Errors
    ///
    /// Returns [`MessageError::Truncated`] if the bytes are shorter than a header.
    pub fn parse(raw: &[u8]) -> Result<Self, MessageError> {
        let (header, _) = RawHeader::read_from_prefix(raw).map_err(|_| MessageError::Truncated)?;
        let remote_bits = (header.bits.get() & 0xff) as u8;
        Ok(Self {
            id: MessageId(header.id.get()),
            destination: PortName(header.local.get()),
            reply_port: PortName(header.remote.get()),
            reply_disposition: Disposition::try_from(remote_bits).ok(),
        })
    }
}

/// Address a built message (from [`decode_reply`]) to `port`, a reply port named in this task, with the
/// disposition the request's reply right arrived with.
pub fn address_reply(message: &mut [u8], port: PortName, how: Disposition) {
    if let Ok((header, _)) = RawHeader::mut_from_prefix(message) {
        header.bits = (header.bits.get() | u32::from(u8::from(how))).into();
        header.remote = port.0.into();
    }
}

/// Why a request could not be turned into a payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EncodeError<E> {
    /// The bytes are not a message the relay carries.
    #[error(transparent)]
    Message(#[from] MessageError),
    /// A callback refused a descriptor, which fails the whole message.
    #[error("a descriptor was refused: {0}")]
    Refused(E),
}

/// A received Mach message, turned into a payload.
///
/// `raw` is the message as the kernel delivered it, header first. Each port descriptor goes to `port` with its index
/// among the descriptors, its name and its disposition, and comes back as the handle to send; each out-of-line
/// descriptor goes to `region` with its index, address and size, and comes back as the bytes, which are appended to
/// the blob, and the descriptor's size is the length of those bytes. The three port fields of the header are zeroed.
///
/// # Errors
///
/// Returns [`EncodeError`] if `raw` is not a whole message or has a descriptor kind that is not carried, or a callback
/// fails; nothing is half built then.
pub fn encode_request<E>(
    raw: &[u8],
    mut port: impl FnMut(usize, PortName, Disposition) -> Result<PortHandle, E>,
    mut region: impl FnMut(usize, u64, u32) -> Result<Vec<u8>, E>,
) -> Result<Vec<u8>, EncodeError<E>> {
    let parsed = Message::parse(raw)?;
    let size = parsed.header.size as usize;
    let mut message = raw[..size].to_vec();
    let mut blob = Vec::new();
    let mut at = HEADER_LEN + size_of::<U32>();
    for (index, descriptor) in parsed.descriptors.iter().enumerate() {
        match *descriptor {
            Descriptor::Port {
                handle,
                disposition,
            } => {
                let replaced =
                    port(index, PortName(handle.0), disposition).map_err(EncodeError::Refused)?;
                message[at..at + 4].copy_from_slice(U32::new(replaced.0).as_bytes());
                at += PORT_LEN;
            }
            Descriptor::Ool { offset, size, .. } => {
                let bytes = region(index, offset, size).map_err(EncodeError::Refused)?;
                // The descriptor says how many bytes are in the blob, whatever the callback returned.
                let placed = u32::try_from(bytes.len()).map_err(|_| MessageError::Region {
                    offset,
                    len: size,
                    blob: blob.len(),
                })?;
                let moved = U64::new(blob.len() as u64);
                message[at..at + 8].copy_from_slice(moved.as_bytes());
                message[at + 12..at + 16].copy_from_slice(U32::new(placed).as_bytes());
                blob.extend_from_slice(&bytes);
                at += OOL_LEN;
            }
        }
    }
    if let Ok((header, _)) = RawHeader::mut_from_prefix(&mut message) {
        header.remote = 0.into();
        header.local = 0.into();
        header.voucher = 0.into();
    }
    message.extend_from_slice(&blob);
    Ok(message)
}

/// A port descriptor of a reply, for the relay to make a right for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplyPort {
    /// Which descriptor of the message it is.
    pub index: usize,
    /// The handle the server named.
    pub handle: PortHandle,
    /// The disposition the server asked for.
    pub disposition: Disposition,
}

/// An out-of-line descriptor of a reply, with its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyRegion {
    /// Which descriptor of the message it is.
    pub index: usize,
    /// The region's bytes.
    pub bytes: Vec<u8>,
}

/// A reply payload read for sending, which resolves nothing: the descriptors are listed and left for the relay.
///
/// Decoding is two phases by construction. This is the first: it only reads, so a payload that fails here has changed
/// nothing. The relay then checks every handle against its tables without changing them, and only when all of them
/// resolve takes the rights, allocates the regions and builds the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedReply {
    /// The message as it will be sent: the header's bits keep only the complex flag and its port fields are zero, and
    /// every descriptor names nothing yet.
    pub message: Vec<u8>,
    /// The port descriptors, in order.
    pub ports: Vec<ReplyPort>,
    /// The out-of-line descriptors, in order.
    pub regions: Vec<ReplyRegion>,
}

/// Read a reply payload for sending.
///
/// # Errors
///
/// Returns [`MessageError`] if the payload is not a whole message or a region is outside the blob.
pub fn decode_reply(payload: &[u8]) -> Result<DecodedReply, MessageError> {
    let parsed = Message::parse(payload)?;
    let size = parsed.header.size as usize;
    let mut message = payload[..size].to_vec();
    let mut ports = Vec::new();
    let mut regions = Vec::new();
    let mut at = HEADER_LEN + size_of::<U32>();
    for (index, descriptor) in parsed.descriptors.iter().enumerate() {
        match *descriptor {
            Descriptor::Port {
                handle,
                disposition,
            } => {
                ports.push(ReplyPort {
                    index,
                    handle,
                    disposition,
                });
                message[at..at + 4].fill(0);
                at += PORT_LEN;
            }
            Descriptor::Ool { offset, size, .. } => {
                let bytes = parsed.region(index).ok_or(MessageError::Region {
                    offset,
                    len: size,
                    blob: parsed.blob.len(),
                })?;
                regions.push(ReplyRegion {
                    index,
                    bytes: bytes.to_vec(),
                });
                message[at..at + 8].fill(0);
                message[at + 8] = 1; // deallocate
                message[at + 9] = u8::from(CopyOption::Virtual);
                at += OOL_LEN;
            }
        }
    }
    if let Ok((header, _)) = RawHeader::mut_from_prefix(&mut message) {
        header.bits = (parsed.header.bits & Bits::COMPLEX).bits().into();
        header.remote = 0.into();
        header.local = 0.into();
        header.voucher = 0.into();
    }
    Ok(DecodedReply {
        message,
        ports,
        regions,
    })
}

/// Builds a message in the forwarded form: a request as the relay sends it, or a reply as the server does.
#[derive(Clone, Debug)]
pub struct MessageBuilder {
    id: MessageId,
    descriptors: Vec<u8>,
    count: u32,
    body: Vec<u8>,
    blob: Vec<u8>,
}

impl MessageBuilder {
    /// A reply to the request with id `request`.
    #[must_use]
    pub const fn reply_to(request: MessageId) -> Self {
        Self::request(request.reply())
    }

    /// A message with id `id`: a request, which has the routine's own id.
    #[must_use]
    pub const fn request(id: MessageId) -> Self {
        Self {
            id,
            descriptors: Vec::new(),
            count: 0,
            body: Vec::new(),
            blob: Vec::new(),
        }
    }

    /// Add a port descriptor. `handle` is [`PortHandle::SESSION`], [`PortHandle::CONNECTION`] or a handle
    /// the relay sent in a request.
    #[must_use]
    pub fn port(mut self, handle: PortHandle, disposition: Disposition) -> Self {
        let raw = RawPort {
            name: handle.0.into(),
            pad1: 0.into(),
            pad2: 0.into(),
            disposition: disposition.into(),
            kind: KIND_PORT,
        };
        self.descriptors.extend_from_slice(raw.as_bytes());
        self.count += 1;
        self
    }

    /// Add an out-of-line region.
    #[must_use]
    pub fn region(mut self, bytes: &[u8]) -> Self {
        let raw = RawOol {
            address: (self.blob.len() as u64).into(),
            deallocate: 1,
            copy: CopyOption::Virtual.into(),
            pad: 0,
            kind: KIND_OOL,
            size: (bytes.len() as u32).into(),
        };
        self.descriptors.extend_from_slice(raw.as_bytes());
        self.blob.extend_from_slice(bytes);
        self.count += 1;
        self
    }

    /// Append inline bytes after the descriptors, padded to four bytes when the message is built.
    #[must_use]
    pub fn body(mut self, bytes: &[u8]) -> Self {
        self.body.extend_from_slice(bytes);
        self
    }

    /// Append a fixed-layout part of the body.
    #[must_use]
    pub fn fixed(self, value: &(impl IntoBytes + Immutable)) -> Self {
        self.body(value.as_bytes())
    }

    /// The payload: the message, then the blob.
    #[must_use]
    pub fn build(self) -> Vec<u8> {
        let complex = self.count > 0;
        let mut message = vec![0; HEADER_LEN];
        if complex {
            message.extend_from_slice(U32::new(self.count).as_bytes());
            message.extend_from_slice(&self.descriptors);
        }
        message.extend_from_slice(&self.body);
        message.resize(message.len().next_multiple_of(4), 0);
        let header = RawHeader {
            bits: if complex { Bits::COMPLEX.bits() } else { 0 }.into(),
            size: (message.len() as u32).into(),
            remote: 0.into(),
            local: 0.into(),
            voucher: 0.into(),
            id: self.id.0.into(),
        };
        message[..HEADER_LEN].copy_from_slice(header.as_bytes());
        message.extend_from_slice(&self.blob);
        message
    }
}

/// The 36-byte reply that carries only a `RetCode`: `mig_reply_error_t`, which is what a stub replies with
/// for an error and for a routine that returns nothing but its status.
#[must_use]
pub fn status_reply(request: MessageId, code: ReturnCode) -> Vec<u8> {
    let reply = RawErrorReply {
        header: RawHeader {
            bits: 0.into(),
            size: (ERROR_REPLY_LEN as u32).into(),
            remote: 0.into(),
            local: 0.into(),
            voucher: 0.into(),
            id: request.reply().0.into(),
        },
        ndr: NdrRecord::LITTLE_ENDIAN,
        code: code.0.into(),
    };
    reply.as_bytes().to_vec()
}

/// The 36-byte `mig_reply_error_t` for the request with id `request`.
#[must_use]
pub fn error_reply(request: MessageId, error: MigError) -> Vec<u8> {
    status_reply(request, error.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `NewConnectionPort` request recorded on Big Sur 20G1443 (calculator), as the kernel delivers it.
    const NEW_CONNECTION_PORT: [u8; 0x5c] = [
        0x12, 0x11, 0x00, 0x80, 0x5c, 0x00, 0x00, 0x00, 0x87, 0x96, 0x01, 0x00, 0x03, 0x21, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x68, 0x74, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x57, 0x43,
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x15, 0x00, 0x00, 0x00, 0x63, 0x6f, 0x6d, 0x2e,
        0x61, 0x70, 0x70, 0x6c, 0x65, 0x2e, 0x63, 0x61, 0x6c, 0x63, 0x75, 0x6c, 0x61, 0x74, 0x6f,
        0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00,
    ];

    #[test]
    fn a_request_with_a_port_becomes_a_payload_with_a_handle() {
        let mut seen = Vec::new();
        let payload = encode_request::<()>(
            &NEW_CONNECTION_PORT,
            |index, name, disposition| {
                seen.push((index, name, disposition));
                Ok(PortHandle(7))
            },
            |_, _, _| unreachable!("the request has no out-of-line region"),
        )
        .unwrap();
        assert_eq!(seen, [(0, PortName(0x14357), Disposition::MoveSend)]);
        let mut expected = NEW_CONNECTION_PORT;
        expected[28..32].copy_from_slice(&7u32.to_le_bytes());
        // The header's three port fields are zeroed, and msgh_id stays.
        expected[8..20].fill(0);
        assert_eq!(payload, expected);
        let message = Message::parse(&payload).unwrap();
        assert_eq!(message.header.id, MessageId(29800));
        assert_eq!(message.port(0), Some(PortHandle(7)));
        assert!(message.header.complex());
    }

    #[test]
    fn the_kernels_header_says_where_to_reply() {
        let delivery = Delivery::parse(&NEW_CONNECTION_PORT).unwrap();
        assert_eq!(
            delivery,
            Delivery {
                id: MessageId(29800),
                destination: PortName(0x2103),
                reply_port: PortName(0x19687),
                reply_disposition: Some(Disposition::MoveSendOnce),
            }
        );
        let mut reply = MessageBuilder::reply_to(MessageId(29800)).build();
        address_reply(&mut reply, PortName(0x19687), Disposition::MoveSendOnce);
        assert_eq!(&reply[..4], &18u32.to_le_bytes());
        assert_eq!(&reply[8..12], &0x19687u32.to_le_bytes());
        assert_eq!(Delivery::parse(&[0; 4]), Err(MessageError::Truncated));
    }

    #[test]
    fn an_out_of_line_region_moves_into_the_blob() {
        // A complex message: one OOL descriptor at address 0x1000 of 5 bytes, then 4 inline bytes.
        let mut raw = vec![0; HEADER_LEN];
        raw[..4].copy_from_slice(&0x8000_1112u32.to_le_bytes());
        raw[20..24].copy_from_slice(&29500i32.to_le_bytes());
        raw.extend_from_slice(&1u32.to_le_bytes());
        raw.extend_from_slice(&0x1000u64.to_le_bytes());
        raw.extend_from_slice(&[1, 1, 0, KIND_OOL]);
        raw.extend_from_slice(&5u32.to_le_bytes());
        raw.extend_from_slice(&[9, 9, 9, 9]);
        let size = raw.len() as u32;
        raw[4..8].copy_from_slice(&size.to_le_bytes());
        let payload = encode_request::<()>(
            &raw,
            |_, _, _| Ok(PortHandle::NULL),
            |index, address, len| {
                assert_eq!((index, address, len), (0, 0x1000, 5));
                Ok(b"hello".to_vec())
            },
        )
        .unwrap();
        let message = Message::parse(&payload).unwrap();
        assert_eq!(message.region(0), Some(&b"hello"[..]));
        assert_eq!(message.body, &[9, 9, 9, 9]);
        assert_eq!(
            message.descriptors,
            [Descriptor::Ool {
                offset: 0,
                size: 5,
                deallocate: true,
                copy: CopyOption::Virtual
            }]
        );
    }

    #[test]
    fn a_reply_lists_ports_and_regions_for_the_relay_to_resolve_and_changes_nothing() {
        let payload = MessageBuilder::reply_to(MessageId(29010))
            .port(PortHandle::SESSION, Disposition::MakeSend)
            .build();
        let reply = decode_reply(&payload).unwrap();
        assert_eq!(
            reply.ports,
            [ReplyPort {
                index: 0,
                handle: PortHandle::SESSION,
                disposition: Disposition::MakeSend
            }]
        );
        assert!(reply.regions.is_empty());
        // The handle is not left in the built message for the kernel to read as a port name.
        assert_eq!(&reply.message[28..32], &[0; 4]);
        assert_eq!(&reply.message[..4], &Bits::COMPLEX.bits().to_le_bytes());

        let payload = MessageBuilder::reply_to(MessageId(29500))
            .region(b"abcdef")
            .fixed(&NdrRecord::LITTLE_ENDIAN)
            .build();
        let reply = decode_reply(&payload).unwrap();
        assert_eq!(
            reply.regions,
            [ReplyRegion {
                index: 0,
                bytes: b"abcdef".to_vec()
            }]
        );
        assert_eq!(&reply.message[28..36], &[0; 8]);
        assert_eq!(&reply.message[36..38], &[1, 1]);
        assert_eq!(
            reply.message.len(),
            Message::parse(&payload).unwrap().header.size as usize
        );
    }

    #[test]
    fn a_failing_callback_fails_the_whole_request_and_a_size_is_what_was_placed() {
        let mut raw = vec![0; HEADER_LEN];
        raw[..4].copy_from_slice(&0x8000_1112u32.to_le_bytes());
        raw.extend_from_slice(&2u32.to_le_bytes());
        for address in [0x1000u64, 0x2000] {
            raw.extend_from_slice(&address.to_le_bytes());
            raw.extend_from_slice(&[1, 1, 0, KIND_OOL]);
            raw.extend_from_slice(&5u32.to_le_bytes());
        }
        let size = raw.len() as u32;
        raw[4..8].copy_from_slice(&size.to_le_bytes());
        let refused = encode_request::<&str>(
            &raw,
            |_, _, _| unreachable!(),
            |index, _, _| {
                if index == 1 {
                    Err("no")
                } else {
                    Ok(vec![0; 5])
                }
            },
        );
        assert_eq!(refused, Err(EncodeError::Refused("no")));
        // A callback that returns fewer bytes than the descriptor said: the descriptor says what is in the blob.
        let payload =
            encode_request::<()>(&raw, |_, _, _| unreachable!(), |_, _, _| Ok(b"ab".to_vec()))
                .unwrap();
        let message = Message::parse(&payload).unwrap();
        assert_eq!(message.region(0), Some(&b"ab"[..]));
        assert_eq!(message.region(1), Some(&b"ab"[..]));
    }

    #[test]
    fn an_error_reply_is_the_36_byte_mig_reply() {
        let reply = error_reply(MessageId(29801), MigError::BadArguments);
        assert_eq!(reply.len(), ERROR_REPLY_LEN);
        assert_eq!(&reply[4..8], &36u32.to_le_bytes());
        assert_eq!(&reply[20..24], &29901i32.to_le_bytes());
        assert_eq!(&reply[24..32], NdrRecord::LITTLE_ENDIAN.as_bytes());
        assert_eq!(&reply[24..32], &[0, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(&reply[32..36], &(-304i32).to_le_bytes());
        assert_eq!(&reply[..4], &[0; 4]);
    }

    #[test]
    fn the_mig_errors_have_their_codes() {
        let codes = [
            (MigError::TypeError, -300),
            (MigError::BadId, -303),
            (MigError::BadArguments, -304),
            (MigError::ServerDied, -308),
        ];
        for (error, code) in codes {
            assert_eq!(i32::from(error), code);
            assert_eq!(MigError::try_from(code), Ok(error));
            assert_eq!(ReturnCode::from(error), ReturnCode(code));
        }
    }

    #[test]
    fn broken_messages_are_refused() {
        assert_eq!(Message::parse(&[0; 8]), Err(MessageError::Truncated));
        let mut short = vec![0; HEADER_LEN];
        short[4..8].copy_from_slice(&99u32.to_le_bytes());
        assert_eq!(Message::parse(&short), Err(MessageError::Size(99)));
        let mut odd = NEW_CONNECTION_PORT;
        odd[39] = 2; // out-of-line ports descriptor
        assert_eq!(Message::parse(&odd), Err(MessageError::Descriptor(2)));
        let mut unknown = NEW_CONNECTION_PORT;
        unknown[38] = 99; // not a mach_msg_type_name_t
        assert_eq!(Message::parse(&unknown), Err(MessageError::Disposition(99)));
        let payload = MessageBuilder::reply_to(MessageId(1)).region(b"xy").build();
        let mut escaped = payload.clone();
        escaped[28..36].copy_from_slice(&100u64.to_le_bytes());
        assert!(matches!(
            decode_reply(&escaped),
            Err(MessageError::Region { .. })
        ));
    }

    #[test]
    fn an_empty_reply_region_is_listed_with_no_bytes() {
        let reply = MessageBuilder::reply_to(MessageId(1)).region(&[]).build();
        let decoded = decode_reply(&reply).unwrap();
        assert_eq!(decoded.regions.len(), 1);
        assert!(decoded.regions[0].bytes.is_empty());
        let parsed = Message::parse(&decoded.message).unwrap();
        assert!(matches!(
            parsed.descriptors[..],
            [Descriptor::Ool {
                offset: 0,
                size: 0,
                ..
            }]
        ));
    }
}
