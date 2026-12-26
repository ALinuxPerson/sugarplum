//! The parts of a message as the kernel reads and writes them, in the host's byte order.
//!
//! The kernel packs a message to four bytes, so a descriptor can start at an address that its struct is not aligned for:
//! copy one out of a message and back ([`Raw`]), and never refer to it in place.

use std::mem::offset_of;

use mach2::message::{
    mach_msg_audit_trailer_t, mach_msg_header_t, mach_msg_ool_descriptor_t,
    mach_msg_ool_ports_descriptor_t, mach_msg_port_descriptor_t,
};
use sugarplum_models::Pid;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

/// A part of a message, copied from and to the message's bytes.
pub(super) trait Raw: FromBytes + IntoBytes + Immutable + Sized {
    /// A copy of the part at the start of `bytes`, or `None` if they are too short for it.
    fn read(bytes: &[u8]) -> Option<Self> {
        Self::read_from_prefix(bytes).ok().map(|(raw, _)| raw)
    }

    /// Change the part at the start of `slot`, as a copy of it, and return what `change` does. Of one that `slot` cuts off,
    /// the missing bytes read as 0 and are not written.
    fn update<R>(slot: &mut [u8], change: impl FnOnce(&mut Self) -> R) -> R {
        let mut raw = Self::new_zeroed();
        let len = slot.len().min(size_of::<Self>());
        raw.as_mut_bytes()[..len].copy_from_slice(&slot[..len]);
        let result = change(&mut raw);
        slot[..len].copy_from_slice(&raw.as_bytes()[..len]);
        result
    }
}

impl Raw for Header {}
impl Raw for AuditTrailer {}
impl Raw for PortDescriptor {}
impl Raw for OolDescriptor {}
impl Raw for OolPortsDescriptor {}

/// `mach_msg_header_t`.
#[derive(Clone, Copy, FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct Header {
    pub(super) bits: u32,
    pub(super) size: u32,
    pub(super) remote: u32,
    pub(super) local: u32,
    pub(super) voucher: u32,
    pub(super) id: i32,
}

pub(super) const HEADER_LEN: usize = size_of::<Header>();
const _: () = assert!(
    HEADER_LEN == size_of::<mach_msg_header_t>()
        && offset_of!(Header, bits) == offset_of!(mach_msg_header_t, msgh_bits)
        && offset_of!(Header, size) == offset_of!(mach_msg_header_t, msgh_size)
        && offset_of!(Header, remote) == offset_of!(mach_msg_header_t, msgh_remote_port)
        && offset_of!(Header, local) == offset_of!(mach_msg_header_t, msgh_local_port)
        && offset_of!(Header, voucher) == offset_of!(mach_msg_header_t, msgh_voucher_port)
        && offset_of!(Header, id) == offset_of!(mach_msg_header_t, msgh_id)
);

impl Header {
    /// Put the header at the start of `message`, which has room for it.
    pub(super) fn write(&self, message: &mut [u8]) {
        message[..HEADER_LEN].copy_from_slice(self.as_bytes());
    }

    pub(super) const fn to_bytes(self) -> [u8; HEADER_LEN] {
        zerocopy::transmute!(self)
    }
}

/// `mach_msg_audit_trailer_t`: type, size, sequence number, security token, audit token.
#[derive(Clone, Copy, FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct AuditTrailer {
    kind: u32,
    pub(super) size: u32,
    sequence: u32,
    security_token: [u32; 2],
    audit_token: [u32; 8],
}

pub(super) const AUDIT_TRAILER_LEN: usize = size_of::<AuditTrailer>();
const _: () = assert!(
    AUDIT_TRAILER_LEN == 52
        && AUDIT_TRAILER_LEN == size_of::<mach_msg_audit_trailer_t>()
        && offset_of!(AuditTrailer, kind)
            == offset_of!(mach_msg_audit_trailer_t, msgh_trailer_type)
        && offset_of!(AuditTrailer, size)
            == offset_of!(mach_msg_audit_trailer_t, msgh_trailer_size)
        && offset_of!(AuditTrailer, sequence) == offset_of!(mach_msg_audit_trailer_t, msgh_seqno)
        && offset_of!(AuditTrailer, security_token)
            == offset_of!(mach_msg_audit_trailer_t, msgh_sender)
        && offset_of!(AuditTrailer, audit_token)
            == offset_of!(mach_msg_audit_trailer_t, msgh_audit)
);

/// The sender's pid is word 5 of the audit token.
const AUDIT_PID_WORD: usize = 5;

impl AuditTrailer {
    /// The sender's pid.
    pub(super) const fn pid(&self) -> Pid {
        Pid(self.audit_token[AUDIT_PID_WORD])
    }
}

pub(super) const KIND_PORT: u8 = 0;
pub(super) const KIND_OOL: u8 = 1;
pub(super) const KIND_OOL_PORTS: u8 = 2;
pub(super) const KIND_OOL_VOLATILE: u8 = 3;
pub(super) const KIND_GUARDED: u8 = 4;
pub(super) const KIND_GUARDED_OOL: u8 = 5;

/// `mach_msg_port_descriptor_t`.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct PortDescriptor {
    pub(super) name: u32,
    pad1: u32,
    pad2: u16,
    pub(super) disposition: u8,
    kind: u8,
}

pub(super) const PORT_DESCRIPTOR_LEN: usize = size_of::<PortDescriptor>();
const _: () = assert!(
    PORT_DESCRIPTOR_LEN == 12
        && PORT_DESCRIPTOR_LEN == size_of::<mach_msg_port_descriptor_t>()
        && offset_of!(PortDescriptor, name) == offset_of!(mach_msg_port_descriptor_t, name)
        && offset_of!(PortDescriptor, disposition)
            == offset_of!(mach_msg_port_descriptor_t, disposition)
        && offset_of!(PortDescriptor, kind) == offset_of!(mach_msg_port_descriptor_t, type_)
);

/// `mach_msg_ool_descriptor_t`, for ordinary and volatile memory. An array of ports has its address, size (a count) and
/// `deallocate` in the same places.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct OolDescriptor {
    pub(super) address: u64,
    pub(super) deallocate: u8,
    pub(super) copy: u8,
    pad: u8,
    pub(super) kind: u8,
    pub(super) size: u32,
}

/// Every kind of descriptor but a port has this length.
pub(super) const OOL_DESCRIPTOR_LEN: usize = size_of::<OolDescriptor>();
const _: () = assert!(
    OOL_DESCRIPTOR_LEN == 16
        && OOL_DESCRIPTOR_LEN == size_of::<mach_msg_ool_descriptor_t>()
        && offset_of!(OolDescriptor, address) == offset_of!(mach_msg_ool_descriptor_t, address)
        && offset_of!(OolDescriptor, deallocate)
            == offset_of!(mach_msg_ool_descriptor_t, deallocate)
        && offset_of!(OolDescriptor, copy) == offset_of!(mach_msg_ool_descriptor_t, copy)
        && offset_of!(OolDescriptor, kind) == offset_of!(mach_msg_ool_descriptor_t, type_)
        && offset_of!(OolDescriptor, size) == offset_of!(mach_msg_ool_descriptor_t, size)
);

/// `mach_msg_ool_ports_descriptor_t`.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct OolPortsDescriptor {
    pub(super) address: u64,
    pub(super) deallocate: u8,
    pub(super) copy: u8,
    pub(super) disposition: u8,
    kind: u8,
    pub(super) count: u32,
}

const _: () = assert!(
    size_of::<OolPortsDescriptor>() == OOL_DESCRIPTOR_LEN
        && size_of::<OolPortsDescriptor>() == size_of::<mach_msg_ool_ports_descriptor_t>()
        && offset_of!(OolPortsDescriptor, address)
            == offset_of!(mach_msg_ool_ports_descriptor_t, address)
        && offset_of!(OolPortsDescriptor, deallocate)
            == offset_of!(mach_msg_ool_ports_descriptor_t, deallocate)
        && offset_of!(OolPortsDescriptor, copy)
            == offset_of!(mach_msg_ool_ports_descriptor_t, copy)
        && offset_of!(OolPortsDescriptor, disposition)
            == offset_of!(mach_msg_ool_ports_descriptor_t, disposition)
        && offset_of!(OolPortsDescriptor, kind)
            == offset_of!(mach_msg_ool_ports_descriptor_t, type_)
        && offset_of!(OolPortsDescriptor, count)
            == offset_of!(mach_msg_ool_ports_descriptor_t, count)
        // What an `OolDescriptor` reads and writes of one.
        && offset_of!(OolPortsDescriptor, address) == offset_of!(OolDescriptor, address)
        && offset_of!(OolPortsDescriptor, deallocate) == offset_of!(OolDescriptor, deallocate)
        && offset_of!(OolPortsDescriptor, count) == offset_of!(OolDescriptor, size)
);

/// Where a descriptor of any kind has its kind byte.
pub(super) const KIND_AT: usize = offset_of!(PortDescriptor, kind);
const _: () = assert!(
    KIND_AT == 11
        && KIND_AT == offset_of!(OolDescriptor, kind)
        && KIND_AT == offset_of!(OolPortsDescriptor, kind)
);
