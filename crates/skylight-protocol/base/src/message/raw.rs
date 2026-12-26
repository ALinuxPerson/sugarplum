//! The parts of a message as they are laid out, and how they are read from and written to its bytes. A write to bytes that
//! are too short for the part does nothing.

use std::mem::offset_of;

use sugarplum_models::{MessageId, PortHandle, PortName, ReturnCode};
use zerocopy::little_endian::{I32, U16, U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::{Bits, CopyOption, Delivery, Descriptor, Disposition, Header, MessageError};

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
pub(super) struct RawHeader {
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

impl RawHeader {
    /// The header at the start of `message`.
    pub(super) fn read(message: &[u8]) -> Result<Self, MessageError> {
        Self::read_from_prefix(message)
            .map(|(raw, _)| raw)
            .map_err(|_| MessageError::Truncated)
    }

    /// Put the header at the start of `message`.
    pub(super) fn write(&self, message: &mut [u8]) {
        let _ = self.write_to_prefix(message);
    }

    /// Name `port` as the remote port of `message`, with the disposition `how` on top of the bits it has.
    pub(super) fn set_remote(message: &mut [u8], port: PortName, how: Disposition) {
        if let Ok((raw, _)) = Self::mut_from_prefix(message) {
            raw.bits = (raw.bits.get() | u32::from(u8::from(how))).into();
            raw.remote = port.0.into();
        }
    }

    /// Name no port in the header of `message`.
    pub(super) fn clear_ports(message: &mut [u8]) {
        if let Ok((raw, _)) = Self::mut_from_prefix(message) {
            raw.remote = 0.into();
            raw.local = 0.into();
            raw.voucher = 0.into();
        }
    }
}

impl From<&RawHeader> for Header {
    fn from(raw: &RawHeader) -> Self {
        Self {
            bits: Bits::from_bits_retain(raw.bits.get()),
            size: raw.size.get(),
            id: MessageId(raw.id.get()),
        }
    }
}

impl From<&RawHeader> for Delivery {
    fn from(raw: &RawHeader) -> Self {
        let remote_bits = (raw.bits.get() & 0xff) as u8;
        Self {
            id: MessageId(raw.id.get()),
            destination: PortName(raw.local.get()),
            reply_port: PortName(raw.remote.get()),
            reply_disposition: Disposition::try_from(remote_bits).ok(),
        }
    }
}

/// The header names no port.
impl From<&Header> for RawHeader {
    fn from(header: &Header) -> Self {
        Self {
            bits: header.bits.bits().into(),
            size: header.size.into(),
            remote: 0.into(),
            local: 0.into(),
            voucher: 0.into(),
            id: header.id.0.into(),
        }
    }
}

pub(super) const KIND_PORT: u8 = 0;
pub(super) const KIND_OOL: u8 = 1;
pub(super) const KIND_OOL_VOLATILE: u8 = 3;

/// A port descriptor, `mach_msg_port_descriptor_t`.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct RawPort {
    name: U32,
    pad1: U32,
    pad2: U16,
    disposition: u8,
    kind: u8,
}

/// An out-of-line descriptor, `mach_msg_ool_descriptor_t` on x86_64.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct RawOol {
    address: U64,
    deallocate: u8,
    copy: u8,
    pad: u8,
    kind: u8,
    size: U32,
}

pub(super) const PORT_LEN: usize = size_of::<RawPort>();
pub(super) const OOL_LEN: usize = size_of::<RawOol>();
const _: () = assert!(PORT_LEN == 12 && OOL_LEN == 16);

/// Where a descriptor of any kind has its kind byte.
pub(super) const KIND_AT: usize = offset_of!(RawPort, kind);
const _: () = assert!(KIND_AT == 11 && KIND_AT == offset_of!(RawOol, kind));

impl RawPort {
    pub(super) fn new(handle: PortHandle, disposition: Disposition) -> Self {
        Self {
            name: handle.0.into(),
            pad1: 0.into(),
            pad2: 0.into(),
            disposition: disposition.into(),
            kind: KIND_PORT,
        }
    }

    /// The descriptor at the start of `bytes`.
    pub(super) fn read(bytes: &[u8]) -> Result<Self, MessageError> {
        Self::read_from_prefix(bytes)
            .map(|(raw, _)| raw)
            .map_err(|_| MessageError::Truncated)
    }

    pub(super) fn append_to(&self, bytes: &mut Vec<u8>) {
        bytes.extend_from_slice(self.as_bytes());
    }

    /// Replace what the descriptor at the start of `bytes` names.
    pub(super) fn set_name(bytes: &mut [u8], handle: PortHandle) {
        if let Ok((raw, _)) = Self::mut_from_prefix(bytes) {
            raw.name = handle.0.into();
        }
    }
}

impl TryFrom<&RawPort> for Descriptor {
    type Error = MessageError;

    fn try_from(raw: &RawPort) -> Result<Self, MessageError> {
        Ok(Self::Port {
            handle: PortHandle(raw.name.get()),
            disposition: Disposition::try_from(raw.disposition)
                .map_err(|_| MessageError::Disposition(raw.disposition))?,
        })
    }
}

impl RawOol {
    /// The region at `offset` of the blob, which the receiver gets as a copy that the sender does not keep.
    pub(super) fn new(offset: u64, size: u32) -> Self {
        Self {
            address: offset.into(),
            deallocate: 1,
            copy: CopyOption::Virtual.into(),
            pad: 0,
            kind: KIND_OOL,
            size: size.into(),
        }
    }

    /// The descriptor at the start of `bytes`.
    pub(super) fn read(bytes: &[u8]) -> Result<Self, MessageError> {
        Self::read_from_prefix(bytes)
            .map(|(raw, _)| raw)
            .map_err(|_| MessageError::Truncated)
    }

    pub(super) fn append_to(&self, bytes: &mut Vec<u8>) {
        bytes.extend_from_slice(self.as_bytes());
    }

    /// Replace where the region of the descriptor at the start of `bytes` is, and how long it is.
    pub(super) fn set_place(bytes: &mut [u8], offset: u64, size: u32) {
        if let Ok((raw, _)) = Self::mut_from_prefix(bytes) {
            raw.address = offset.into();
            raw.size = size.into();
        }
    }

    /// Name no region in the descriptor at the start of `bytes`, and ask for a copy that the sender does not keep. The size
    /// stays.
    pub(super) fn blank(bytes: &mut [u8]) {
        if let Ok((raw, _)) = Self::mut_from_prefix(bytes) {
            raw.address = 0.into();
            raw.deallocate = 1;
            raw.copy = CopyOption::Virtual.into();
        }
    }
}

impl TryFrom<&RawOol> for Descriptor {
    type Error = MessageError;

    fn try_from(raw: &RawOol) -> Result<Self, MessageError> {
        Ok(Self::Ool {
            offset: raw.address.get(),
            size: raw.size.get(),
            deallocate: raw.deallocate != 0,
            copy: CopyOption::try_from(raw.copy).map_err(|_| MessageError::CopyOption(raw.copy))?,
        })
    }
}

/// A MIG error reply, `mig_reply_error_t`.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct RawErrorReply {
    header: RawHeader,
    ndr: NdrRecord,
    code: I32,
}

/// Bytes of a MIG error reply: header, NDR record and `RetCode`.
pub const ERROR_REPLY_LEN: usize = size_of::<RawErrorReply>();
const _: () = assert!(ERROR_REPLY_LEN == 36);

impl RawErrorReply {
    /// The reply with id `id`.
    pub(super) fn new(id: MessageId, code: ReturnCode) -> Self {
        let header = Header {
            bits: Bits::empty(),
            size: ERROR_REPLY_LEN as u32,
            id,
        };
        Self {
            header: (&header).into(),
            ndr: NdrRecord::LITTLE_ENDIAN,
            code: code.0.into(),
        }
    }

    pub(super) fn to_vec(&self) -> Vec<u8> {
        self.as_bytes().to_vec()
    }
}
