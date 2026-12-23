//! `uchr` keyboard layouts: the tables that turn virtual key codes into characters, read as `UCKeyTranslate` reads them.
//!
//! The format is public (`UCKeyboardLayout` in CarbonCore's `UnicodeUtilities.h`); `n` is a count and all numbers are
//! little-endian. Offsets are from the start of the layout, except in the sequence index:
//!
//! ```text
//! layout      = u16 0x1002, u16 version, u32 feature info, u32 n, n * type
//! type        = u32 first, u32 last keyboard type, then five u32 offsets:
//!               modifiers, characters, states (0: none), terminators (0: none), sequences (0: none)
//! modifiers   = u16 0x3001, u16 default table, u32 n, n * u8 table         by modifier state
//! characters  = u16 0x4001, u16 keys in a table, u32 n, n * u32 offset     of a table of u16 outputs, by key code
//! states      = u16 0x5001, u16 n, n * u32 offset                          of a state record
//! terminators = u16 0x6001, u16 n, n * u16 text                            by dead-key state, from 1
//! sequences   = u16 0x7001, u16 n, (n + 1) * u16 offset from this table    of UTF-16 text; the next offset ends it
//! ```
//!
//! An output is a UTF-16 unit, an index of a state record (top bits 01) or of a sequence (top bits 10). A state record
//! says what a key types and which dead-key state follows, for each state the keyboard can be in.
//!
//! The rules the header leaves open are from `UCKeyTranslate` in Big Sur 20G1443's CarbonCore, and
//! `tests/key_layouts.rs` compares this module with the Mac's own over every installed layout.
//!
//! A layout comes from any client, so nothing in it is trusted: every read is checked. [`Layout::parse`] checks what has a
//! fixed cost for each keyboard type, and [`Layout::translate`] reports what else is wrong when a key reaches it.

use sugarplum_models::{EventFlags, KeyAction, KeyboardType, VirtualKeycode};
use zerocopy::FromBytes;
use zerocopy::little_endian::{U16, U32};

const LAYOUT_FORMAT: u16 = 0x1002;
const MODIFIERS_FORMAT: u16 = 0x3001;
const CHARACTERS_FORMAT: u16 = 0x4001;
const STATES_FORMAT: u16 = 0x5001;
const TERMINATORS_FORMAT: u16 = 0x6001;
const SEQUENCES_FORMAT: u16 = 0x7001;

/// What errors call a state record.
const STATE_RECORD: &str = "state record";

/// The two forms of a state record's entries: [`TerminalEntry`] and [`RangeEntry`].
const TERMINAL_ENTRIES: u16 = 1;
const RANGE_ENTRIES: u16 = 2;

/// An output from here on types nothing. A key that is in no table acts as if it had the last one.
const FIRST_NO_OUTPUT: u16 = 0xfffe;
const NO_OUTPUT: u16 = 0xffff;

/// Why a layout cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LayoutError {
    /// Something runs past the end of the data.
    #[error("the {table} at offset {at} runs past the end")]
    PastEnd {
        /// What does.
        table: &'static str,
        /// Where it starts.
        at: usize,
    },
    /// A table does not start with its format word.
    #[error("the {table} at offset {at} has the unknown format {format:#06x}")]
    Format {
        /// The table.
        table: &'static str,
        /// Where it starts.
        at: usize,
        /// The word it starts with.
        format: u16,
    },
    /// The layout is for no keyboard type.
    #[error("the layout has no keyboard types")]
    NoKeyboardTypes,
    /// A key names a state record the layout does not have.
    #[error("a key uses state record {0}, which is missing")]
    NoStateRecord(u16),
    /// A sequence ends before it starts.
    #[error("sequence {0} ends before it starts")]
    BackwardSequence(u16),
}

/// Why a key was not translated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TranslateError {
    /// The key types more than fits (`kUCOutputBufferTooSmall`, -25340). The buffer is full.
    #[error("the key types more than the buffer holds")]
    BufferTooSmall,
    /// The key reached a damaged part of the layout.
    #[error(transparent)]
    Layout(#[from] LayoutError),
}

bitflags::bitflags! {
    /// The modifiers a layout tells apart: Carbon's `EventModifiers` shifted right by eight bits.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct CarbonModifiers: u8 {
        /// Command is held.
        const COMMAND = 1;
        /// Shift is held.
        const SHIFT = 1 << 1;
        /// Caps Lock is on.
        const CAPS_LOCK = 1 << 2;
        /// Option is held.
        const OPTION = 1 << 3;
        /// Control is held.
        const CONTROL = 1 << 4;
    }
}

impl From<EventFlags> for CarbonModifiers {
    fn from(flags: EventFlags) -> Self {
        [
            (EventFlags::COMMAND, Self::COMMAND),
            (EventFlags::SHIFT, Self::SHIFT),
            (EventFlags::ALPHA_SHIFT, Self::CAPS_LOCK),
            (EventFlags::ALTERNATE, Self::OPTION),
            (EventFlags::CONTROL, Self::CONTROL),
        ]
        .into_iter()
        .filter(|(flag, _)| flags.contains(*flag))
        .map(|(_, modifier)| modifier)
        .collect()
    }
}

/// `UCKeyTranslate`'s dead-key state, 0 for none. The low half is the state the next key press starts from. The high half
/// is the state the last one started from, so that an autorepeat types the same again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeadKeyState(pub u32);

impl DeadKeyState {
    fn new(next: u16, last: u16) -> Self {
        Self(u32::from(last) << 16 | u32::from(next))
    }

    const fn next(self) -> u16 {
        self.0 as u16
    }

    const fn last(self) -> u16 {
        (self.0 >> 16) as u16
    }
}

/// A key to translate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keystroke {
    /// The key.
    pub code: VirtualKeycode,
    /// What it does.
    pub action: KeyAction,
    /// The modifiers held.
    pub modifiers: CarbonModifiers,
    /// The keyboard's type (`LMGetKbdType`).
    pub keyboard_type: KeyboardType,
    /// Whether a dead key waits for the next key. If not (`kUCKeyTranslateNoDeadKeysMask`), it types its own character.
    pub dead_keys: bool,
}

/// How a layout starts. The [`TypeEntry`]s follow.
#[derive(FromBytes)]
#[repr(C)]
struct LayoutHeader {
    _format: U16,
    _version: U16,
    _feature_info: U32,
    types: U32,
}
const _: () = assert!(size_of::<LayoutHeader>() == 12);

/// A range of keyboard types and the offsets of its tables.
#[derive(FromBytes)]
#[repr(C)]
struct TypeEntry {
    first: U32,
    last: U32,
    modifiers: U32,
    characters: U32,
    states: U32,
    terminators: U32,
    sequences: U32,
}
const _: () = assert!(size_of::<TypeEntry>() == 28);

/// How a modifier table starts. The table numbers (`u8`s) follow.
#[derive(FromBytes)]
#[repr(C)]
struct ModifiersHeader {
    _format: U16,
    default_table: U16,
    count: U32,
}
const _: () = assert!(size_of::<ModifiersHeader>() == 8);

/// How a character table index starts. The offsets (`u32`s) follow.
#[derive(FromBytes)]
#[repr(C)]
struct CharactersHeader {
    _format: U16,
    keys: U16,
    count: U32,
}
const _: () = assert!(size_of::<CharactersHeader>() == 8);

/// How a state record index, a terminator table and a sequence index start. Their items follow.
#[derive(FromBytes)]
#[repr(C)]
struct ListHeader {
    _format: U16,
    count: U16,
}
const _: () = assert!(size_of::<ListHeader>() == 4);

/// How a state record starts: what the key types from state 0, and the state that follows. [`StateEntries`] is next.
#[derive(FromBytes)]
#[repr(C)]
struct StateZero {
    text: U16,
    next: U16,
}
const _: () = assert!(size_of::<StateZero>() == 4);

/// What a state record has for the other states. The entries follow, in the form that `format` says.
#[derive(FromBytes)]
#[repr(C)]
struct StateEntries {
    count: U16,
    format: U16,
}
const _: () = assert!(size_of::<StateEntries>() == 4);

/// What a key types from one state. No state follows.
#[derive(FromBytes)]
#[repr(C)]
struct TerminalEntry {
    state: U16,
    text: U16,
}
const _: () = assert!(size_of::<TerminalEntry>() == 4);

/// What a key types from the states `start` to `start + range`, and the state that follows. Both go up by `multiplier` for
/// each state past the first.
#[derive(FromBytes)]
#[repr(C)]
struct RangeEntry {
    start: U16,
    range: u8,
    multiplier: u8,
    text: U16,
    next: U16,
}
const _: () = assert!(size_of::<RangeEntry>() == 8);

/// `count` equal items that lie inside the layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Array {
    at: usize,
    count: usize,
}

/// The tables for a range of keyboard types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TypeTables {
    first: KeyboardType,
    last: KeyboardType,
    /// For each modifier state, the number of its character table (`u8`s).
    modifiers: Array,
    /// The character table of the other modifier states.
    default_table: usize,
    /// The offsets of the character tables (`u32`s).
    characters: Array,
    /// How many keys each character table has.
    keys: usize,
    /// The offsets of the state records (`u32`s).
    states: Array,
    /// What a dead key types when the next key does not combine with it (`u16`s, for the states from 1).
    terminators: Array,
    /// Where the sequences start and end (`u16`s, one more than there are sequences), from `sequences_at`.
    sequences: Array,
    sequences_at: usize,
}

/// A checked keyboard layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    data: Data,
    default_type: TypeTables,
    other_types: Vec<TypeTables>,
}

/// The bytes of a layout, with checked reads.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Data(Vec<u8>);

impl Data {
    /// Read what is at `at`.
    fn read<T: FromBytes>(&self, table: &'static str, at: usize) -> Result<T, LayoutError> {
        self.0
            .get(at..)
            .and_then(|rest| T::read_from_prefix(rest).ok())
            .map(|(value, _)| value)
            .ok_or(LayoutError::PastEnd { table, at })
    }

    /// Read item `index` of the `T`s that start at `at`.
    fn item<T: FromBytes>(
        &self,
        table: &'static str,
        at: usize,
        index: usize,
    ) -> Result<T, LayoutError> {
        // An offset too large to compute is past the end too.
        self.read(
            table,
            at.saturating_add(index.saturating_mul(size_of::<T>())),
        )
    }

    /// Read the header of the table at `at`, which has to start with the format word `expected`.
    fn header<T: FromBytes>(
        &self,
        table: &'static str,
        at: usize,
        expected: u16,
    ) -> Result<T, LayoutError> {
        match self.read::<U16>(table, at)?.get() {
            format if format == expected => self.read(table, at),
            format => Err(LayoutError::Format { table, at, format }),
        }
    }

    /// The array of `count` `T`s at `at`.
    fn array<T>(&self, table: &'static str, at: usize, count: usize) -> Result<Array, LayoutError> {
        count
            .checked_mul(size_of::<T>())
            .and_then(|length| at.checked_add(length))
            .filter(|&end| end <= self.0.len())
            .map(|_| Array { at, count })
            .ok_or(LayoutError::PastEnd { table, at })
    }

    /// Check the tables that a keyboard type names.
    fn tables(&self, entry: &TypeEntry) -> Result<TypeTables, LayoutError> {
        const EMPTY: Array = Array { at: 0, count: 0 };
        const MODIFIERS: &str = "modifier table";
        const CHARACTERS: &str = "character table index";
        const STATES: &str = "state record index";
        const TERMINATORS: &str = "terminator table";
        const SEQUENCES: &str = "sequence index";

        let at = entry.modifiers.get() as usize;
        let header: ModifiersHeader = self.header(MODIFIERS, at, MODIFIERS_FORMAT)?;
        let default_table = header.default_table.get().into();
        let modifiers = self.array::<u8>(
            MODIFIERS,
            at + size_of::<ModifiersHeader>(),
            header.count.get() as usize,
        )?;

        let at = entry.characters.get() as usize;
        let header: CharactersHeader = self.header(CHARACTERS, at, CHARACTERS_FORMAT)?;
        let keys = header.keys.get().into();
        let characters = self.array::<U32>(
            CHARACTERS,
            at + size_of::<CharactersHeader>(),
            header.count.get() as usize,
        )?;

        let states = match entry.states.get() as usize {
            0 => EMPTY,
            at => {
                let header: ListHeader = self.header(STATES, at, STATES_FORMAT)?;
                let count = header.count.get().into();
                self.array::<U32>(STATES, at + size_of::<ListHeader>(), count)?
            }
        };
        let terminators = match entry.terminators.get() as usize {
            0 => EMPTY,
            at => {
                let header: ListHeader = self.header(TERMINATORS, at, TERMINATORS_FORMAT)?;
                let count = header.count.get().into();
                self.array::<U16>(TERMINATORS, at + size_of::<ListHeader>(), count)?
            }
        };
        let sequences_at = entry.sequences.get() as usize;
        let sequences = match sequences_at {
            0 => EMPTY,
            at => {
                let header: ListHeader = self.header(SEQUENCES, at, SEQUENCES_FORMAT)?;
                let count = usize::from(header.count.get()) + 1;
                self.array::<U16>(SEQUENCES, at + size_of::<ListHeader>(), count)?
            }
        };
        Ok(TypeTables {
            first: KeyboardType(entry.first.get()),
            last: KeyboardType(entry.last.get()),
            modifiers,
            default_table,
            characters,
            keys,
            states,
            terminators,
            sequences,
            sequences_at,
        })
    }
}

/// The text typed so far, in the caller's buffer.
struct Output<'a> {
    buffer: &'a mut [u16],
    length: usize,
}

impl Output<'_> {
    fn push(&mut self, unit: u16) -> Result<(), TranslateError> {
        let slot = self
            .buffer
            .get_mut(self.length)
            .ok_or(TranslateError::BufferTooSmall)?;
        *slot = unit;
        self.length += 1;
        Ok(())
    }
}

impl Layout {
    /// Read a layout.
    ///
    /// # Errors
    ///
    /// If the header, a keyboard type or one of the tables it names is damaged.
    pub fn parse(bytes: &[u8]) -> Result<Self, LayoutError> {
        const HEADER: &str = "layout header";
        const TYPES: &str = "list of keyboard types";
        let data = Data(bytes.to_vec());
        let header: LayoutHeader = data.header(HEADER, 0, LAYOUT_FORMAT)?;
        let types = data.array::<TypeEntry>(
            TYPES,
            size_of::<LayoutHeader>(),
            header.types.get() as usize,
        )?;
        let mut types =
            (0..types.count).map(|index| data.tables(&data.item(TYPES, types.at, index)?));
        let default_type = types.next().ok_or(LayoutError::NoKeyboardTypes)??;
        let other_types = types.collect::<Result<_, _>>()?;
        Ok(Self {
            data,
            default_type,
            other_types,
        })
    }

    /// Write what a key types into `buffer`, and return how many UTF-16 units that is. `dead_state` carries a dead key from
    /// one key to the next.
    ///
    /// # Errors
    ///
    /// If the text does not fit or the key reaches a damaged part of the layout. `dead_state` is then unchanged.
    pub fn translate(
        &self,
        key: Keystroke,
        dead_state: &mut DeadKeyState,
        buffer: &mut [u16],
    ) -> Result<usize, TranslateError> {
        let tables = self.tables(key.keyboard_type);
        let mut output = Output { buffer, length: 0 };
        // The state this key starts from, and the one to remember as such.
        let next = dead_state.next();
        let (state, last) = match key.action {
            KeyAction::Down => (next, next),
            KeyAction::Up => (next, 0),
            KeyAction::AutoRepeat => (dead_state.last(), dead_state.last()),
        };
        // Only a press can leave a dead key waiting.
        let waits = key.dead_keys && key.action != KeyAction::Up;

        let typed = self.key_output(tables, key)?;
        *dead_state = if typed & 0xc000 == 0x4000 {
            let record = self.state_record(tables, typed & 0x3fff)?;
            let zero: StateZero = self.data.read(STATE_RECORD, record)?;
            let (from_zero, next_from_zero) = (zero.text.get(), zero.next.get());
            if state == 0 {
                self.emit(tables, from_zero, &mut output)?;
                if waits {
                    DeadKeyState::new(next_from_zero, last)
                } else {
                    self.emit_terminator(tables, next_from_zero, &mut output)?;
                    DeadKeyState::new(next, last)
                }
            } else if let Some((text, after)) = self.state_entry(record, state)? {
                self.emit(tables, text, &mut output)?;
                if waits {
                    DeadKeyState::new(after, last)
                } else {
                    self.emit_terminator(tables, after, &mut output)?;
                    DeadKeyState::new(0, last)
                }
            } else {
                // The key does not combine with the dead key: both are typed.
                self.emit_terminator(tables, state, &mut output)?;
                self.emit(tables, from_zero, &mut output)?;
                DeadKeyState::new(if waits { next_from_zero } else { 0 }, 0)
            }
        } else if state == 0 {
            self.emit(tables, typed, &mut output)?;
            DeadKeyState::new(next, last)
        } else {
            self.emit_terminator(tables, state, &mut output)?;
            self.emit(tables, typed, &mut output)?;
            DeadKeyState::default()
        };
        Ok(output.length)
    }

    /// The tables for a keyboard type: the first entry that names it, or the default one.
    fn tables(&self, keyboard_type: KeyboardType) -> &TypeTables {
        // Apple's own types come in threes, and layouts name only the kind: 204 ANSI, 205 ISO and 206 JIS.
        let keyboard_type = match keyboard_type.0 {
            number @ 31..=193 => KeyboardType(204 + (number - 1) % 3),
            _ => keyboard_type,
        };
        self.other_types
            .iter()
            .find(|tables| (tables.first..=tables.last).contains(&keyboard_type))
            .unwrap_or(&self.default_type)
    }

    /// The output the character tables have for a key.
    fn key_output(&self, tables: &TypeTables, key: Keystroke) -> Result<u16, LayoutError> {
        const CHARACTERS: &str = "character table";
        let modifiers = usize::from(key.modifiers.bits());
        let table = if modifiers < tables.modifiers.count {
            self.data
                .item::<u8>("modifier table", tables.modifiers.at, modifiers)?
                .into()
        } else {
            tables.default_table
        };
        let code = usize::from(key.code.0);
        if code >= tables.keys || table >= tables.characters.count {
            return Ok(NO_OUTPUT);
        }
        let table = self
            .data
            .item::<U32>(CHARACTERS, tables.characters.at, table)?;
        let output = self
            .data
            .item::<U16>(CHARACTERS, table.get() as usize, code)?;
        Ok(output.get())
    }

    /// Where a state record is.
    fn state_record(&self, tables: &TypeTables, index: u16) -> Result<usize, LayoutError> {
        if usize::from(index) >= tables.states.count {
            return Err(LayoutError::NoStateRecord(index));
        }
        let record = self
            .data
            .item::<U32>(STATE_RECORD, tables.states.at, index.into())?;
        Ok(record.get() as usize)
    }

    /// What a state record says for a state that is not 0: the text, and the state that follows. `None` if it has no entry
    /// for it. The entries are sorted by state.
    fn state_entry(&self, record: usize, state: u16) -> Result<Option<(u16, u16)>, LayoutError> {
        let at = record + size_of::<StateZero>();
        // A record without entries may end after their number.
        if self.data.read::<U16>(STATE_RECORD, at)?.get() == 0 {
            return Ok(None);
        }
        let header: StateEntries = self.data.read(STATE_RECORD, at)?;
        let count = header.count.get().into();
        let entries_at = at + size_of::<StateEntries>();
        match header.format.get() {
            TERMINAL_ENTRIES => {
                let entries = self
                    .data
                    .array::<TerminalEntry>(STATE_RECORD, entries_at, count)?;
                for index in 0..entries.count {
                    let entry: TerminalEntry = self.data.item(STATE_RECORD, entries.at, index)?;
                    let entry_state = entry.state.get();
                    if state <= entry_state {
                        return Ok((state == entry_state).then_some((entry.text.get(), 0)));
                    }
                }
            }
            RANGE_ENTRIES => {
                let entries = self
                    .data
                    .array::<RangeEntry>(STATE_RECORD, entries_at, count)?;
                for index in 0..entries.count {
                    let entry: RangeEntry = self.data.item(STATE_RECORD, entries.at, index)?;
                    let Some(past_start) = state.checked_sub(entry.start.get()) else {
                        break;
                    };
                    if past_start > entry.range.into() {
                        continue;
                    }
                    // At most 255 * 255.
                    let step = past_start * u16::from(entry.multiplier);
                    let stepped =
                        |value: u16, steps: bool| value.wrapping_add(if steps { step } else { 0 });
                    let (text, after) = (entry.text.get(), entry.next.get());
                    return Ok(Some((
                        stepped(text, text < FIRST_NO_OUTPUT),
                        stepped(after, after != 0),
                    )));
                }
            }
            format => {
                return Err(LayoutError::Format {
                    table: STATE_RECORD,
                    at: record,
                    format,
                });
            }
        }
        Ok(None)
    }

    /// Type an output that is not a state record: a sequence, a unit, or nothing.
    fn emit(
        &self,
        tables: &TypeTables,
        text: u16,
        output: &mut Output<'_>,
    ) -> Result<(), TranslateError> {
        const SEQUENCES: &str = "sequence";
        let index = text & 0x3fff;
        // There is one more offset than there are sequences. An index past the last is the character itself.
        if text & 0xc000 != 0x8000 || usize::from(index) + 1 >= tables.sequences.count {
            return match text {
                FIRST_NO_OUTPUT.. => Ok(()),
                unit => output.push(unit),
            };
        }
        let offset = |index| {
            self.data
                .item::<U16>(SEQUENCES, tables.sequences.at, index)
                .map(U16::get)
        };
        let start = offset(index.into())?;
        let length = offset(usize::from(index) + 1)?
            .checked_sub(start)
            .ok_or(LayoutError::BackwardSequence(index))?;
        let units = self.data.array::<U16>(
            SEQUENCES,
            tables.sequences_at + usize::from(start),
            usize::from(length / 2),
        )?;
        for index in 0..units.count {
            let unit: U16 = self.data.item(SEQUENCES, units.at, index)?;
            output.push(unit.get())?;
        }
        Ok(())
    }

    /// Type what a dead-key state gives by itself: nothing for 0, or for a state with no terminator.
    fn emit_terminator(
        &self,
        tables: &TypeTables,
        state: u16,
        output: &mut Output<'_>,
    ) -> Result<(), TranslateError> {
        match state.checked_sub(1).map(usize::from) {
            Some(index) if index < tables.terminators.count => {
                let text: U16 = self
                    .data
                    .item("terminator table", tables.terminators.at, index)?;
                self.emit(tables, text.get(), output)
            }
            _ => Ok(()),
        }
    }
}
