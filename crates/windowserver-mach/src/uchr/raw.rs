//! The parts of a `uchr` layout as they are laid out.

use zerocopy::FromBytes;
use zerocopy::little_endian::{U16, U32};

/// How a layout starts. The [`TypeEntry`]s follow.
#[derive(FromBytes)]
#[repr(C)]
pub(super) struct LayoutHeader {
    _format: U16,
    _version: U16,
    _feature_info: U32,
    pub(super) types: U32,
}
const _: () = assert!(size_of::<LayoutHeader>() == 12);

/// A range of keyboard types and the offsets of its tables.
#[derive(FromBytes)]
#[repr(C)]
pub(super) struct TypeEntry {
    pub(super) first: U32,
    pub(super) last: U32,
    pub(super) modifiers: U32,
    pub(super) characters: U32,
    pub(super) states: U32,
    pub(super) terminators: U32,
    pub(super) sequences: U32,
}
const _: () = assert!(size_of::<TypeEntry>() == 28);

/// How a modifier table starts. The table numbers (`u8`s) follow.
#[derive(FromBytes)]
#[repr(C)]
pub(super) struct ModifiersHeader {
    _format: U16,
    pub(super) default_table: U16,
    pub(super) count: U32,
}
const _: () = assert!(size_of::<ModifiersHeader>() == 8);

/// How a character table index starts. The offsets (`u32`s) follow.
#[derive(FromBytes)]
#[repr(C)]
pub(super) struct CharactersHeader {
    _format: U16,
    pub(super) keys: U16,
    pub(super) count: U32,
}
const _: () = assert!(size_of::<CharactersHeader>() == 8);

/// How a state record index, a terminator table and a sequence index start. Their items follow.
#[derive(FromBytes)]
#[repr(C)]
pub(super) struct ListHeader {
    _format: U16,
    pub(super) count: U16,
}
const _: () = assert!(size_of::<ListHeader>() == 4);

/// How a state record starts: what the key types from state 0, and the state that follows. [`StateEntries`] is next.
#[derive(FromBytes)]
#[repr(C)]
pub(super) struct StateZero {
    pub(super) text: U16,
    pub(super) next: U16,
}
const _: () = assert!(size_of::<StateZero>() == 4);

/// What a state record has for the other states. The entries follow, in the form that `format` says.
#[derive(FromBytes)]
#[repr(C)]
pub(super) struct StateEntries {
    pub(super) count: U16,
    pub(super) format: U16,
}
const _: () = assert!(size_of::<StateEntries>() == 4);

/// What a key types from one state. No state follows.
#[derive(FromBytes)]
#[repr(C)]
pub(super) struct TerminalEntry {
    pub(super) state: U16,
    pub(super) text: U16,
}
const _: () = assert!(size_of::<TerminalEntry>() == 4);

/// What a key types from the states `start` to `start + range`, and the state that follows. Both go up by `multiplier` for
/// each state past the first.
#[derive(FromBytes)]
#[repr(C)]
pub(super) struct RangeEntry {
    pub(super) start: U16,
    pub(super) range: u8,
    pub(super) multiplier: u8,
    pub(super) text: U16,
    pub(super) next: U16,
}
const _: () = assert!(size_of::<RangeEntry>() == 8);
