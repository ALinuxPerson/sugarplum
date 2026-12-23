//! A small made-up `uchr` keyboard layout that has every feature of the format.
//!
//! Keys are named by their virtual key codes; letters and Tab are where a US keyboard has them.
//!
//! | Key | Plain | Shift | Caps Lock | Option | Control and all else |
//! | --- | --- | --- | --- | --- | --- |
//! | A | `a`, combines: á à | `A` | `A` | `å` | 1 |
//! | E | `e`, combines: U+0200 U+0202, or state 10 or 13 | `E` | `E` | | |
//! | U | `u`, combines: U+0250 and then state 3 | | | | |
//! | Q | `q` | `Q` | `Q` | | 17 |
//! | `[` | dead key, state 1 (´) | dead key, state 2 (`) | | dead key, state 4 (nothing) | |
//! | `]` | the sequence `ch` | | | | |
//! | `\` | a sequence of 25 `x` | | | | |
//! | `;` | U+8005, which looks like a sequence | | | | |
//! | `'` | nothing (0xfffe) | | | | |
//! | `,` | state record 63, which is missing | | | | |
//! | Tab, Backspace | 9, 8 | the same | the same | the same | the same |
//!
//! State 3 gives `ch` when nothing combines with it. The ISO and JIS keyboards have tables of their own in which A types
//! `z`, and no dead keys and sequences.

#![allow(
    dead_code,
    reason = "each test that includes this uses only some of the keys"
)]

/// The A key.
pub const A: u16 = 0;
/// The E key.
pub const E: u16 = 14;
/// The Q key.
pub const Q: u16 = 12;
/// The U key.
pub const U: u16 = 32;
/// The `[` key, which is dead.
pub const DEAD: u16 = 33;
/// The `]` key, which types a sequence.
pub const SEQUENCE: u16 = 30;
/// The `\` key, which types a sequence of [`LONG_LENGTH`] units.
pub const LONG: u16 = 42;
/// The `;` key, which has the index of a sequence that is not there.
pub const LITERAL: u16 = 41;
/// The `'` key, which types nothing.
pub const SILENT: u16 = 39;
/// The `,` key, which has the index of a state record that is not there.
pub const DAMAGED: u16 = 43;
/// The Tab key.
pub const TAB: u16 = 48;
/// The Backspace key.
pub const BACKSPACE: u16 = 51;

/// How many keys the character tables have.
pub const KEYS: u16 = 52;
/// How many units the [`LONG`] key types.
pub const LONG_LENGTH: usize = 25;

const NOTHING: u16 = 0xffff;
const RECORD: u16 = 0x4000;
const TEXT_SEQUENCE: u16 = 0x8000;

/// The bytes of the layout.
pub fn synthetic_layout() -> Vec<u8> {
    let mut bytes = Vec::new();
    let words = |bytes: &mut Vec<u8>, values: &[u16]| {
        bytes.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    };
    let offset = |bytes: &mut Vec<u8>, at: usize, value: usize| {
        bytes[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
    };
    let table = |keys: &[(u16, u16)]| {
        let mut table = vec![NOTHING; KEYS.into()];
        table[usize::from(TAB)] = 9;
        table[usize::from(BACKSPACE)] = 8;
        for &(key, output) in keys {
            table[usize::from(key)] = output;
        }
        table
    };

    // The header, and two keyboard types whose offsets are filled in below.
    words(&mut bytes, &[0x1002, 0x0100, 0, 0, 2, 0]);
    let types = [bytes.len(), bytes.len() + 28];
    words(&mut bytes, &[0; 14]);
    words(&mut bytes, &[205, 0, 206, 0]);
    words(&mut bytes, &[0; 10]);

    // Plain 0, Shift 1, Caps Lock 2, Option 3, Control 4. Of the 32 modifier states only 17 are listed.
    let modifiers = bytes.len();
    words(&mut bytes, &[0x3001, 4, 17, 0]);
    bytes.extend([0, 0, 1, 1, 2, 2, 1, 1, 3, 3, 3, 3, 3, 3, 3, 3, 4, 0, 0, 0]);

    let index = |bytes: &mut Vec<u8>, tables: &[Vec<u16>]| {
        let at = bytes.len();
        words(bytes, &[0x4001, KEYS, tables.len() as u16, 0]);
        words(bytes, &vec![0; tables.len() * 2]);
        for (number, table) in tables.iter().enumerate() {
            let start = bytes.len();
            offset(bytes, at + 8 + number * 4, start);
            words(bytes, table);
        }
        at
    };
    let letters = [(A, 65), (E, 69), (Q, 81)];
    let characters = index(
        &mut bytes,
        &[
            table(&[
                (A, RECORD),
                (E, RECORD | 1),
                (U, RECORD | 2),
                (Q, 113),
                (DEAD, RECORD | 3),
                (SEQUENCE, TEXT_SEQUENCE),
                (LONG, TEXT_SEQUENCE | 1),
                (LITERAL, TEXT_SEQUENCE | 5),
                (SILENT, 0xfffe),
                (DAMAGED, RECORD | 63),
            ]),
            table(&[letters[0], letters[1], letters[2], (DEAD, RECORD | 4)]),
            table(&letters),
            table(&[(A, 0xe5), (DEAD, RECORD | 5)]),
            table(&[(A, 1), (Q, 17)]),
        ],
    );
    let other_characters = index(&mut bytes, &[table(&[(A, 122), (SEQUENCE, TEXT_SEQUENCE)])]);

    // Each record: the text and the next state from no state, the number and the form of the entries, the entries.
    let records: [&[u16]; 6] = [
        // Form 1: a state and its text.
        &[97, 0, 2, 1, 1, 0xe1, 2, 0xe0],
        // Form 2: the first state, how many follow it (low byte) and the step (high byte), the text, the next state.
        &[101, 0, 2, 2, 1, 0x0201, 0x200, 0, 3, 0x0301, NOTHING, 10],
        &[117, 0, 1, 2, 1, 0, 0x250, 3],
        &[NOTHING, 1, 0, 0],
        &[NOTHING, 2, 0, 0],
        &[NOTHING, 4, 0, 0],
    ];
    let states = bytes.len();
    words(&mut bytes, &[0x5001, records.len() as u16]);
    words(&mut bytes, &vec![0; records.len() * 2]);
    for (number, record) in records.iter().enumerate() {
        let start = bytes.len();
        offset(&mut bytes, states + 4 + number * 4, start);
        words(&mut bytes, record);
    }

    let terminators = bytes.len();
    words(&mut bytes, &[0x6001, 3, 0xb4, 0x60, TEXT_SEQUENCE, 0]);

    let sequences = bytes.len();
    let ends = [10, 14, 14 + 2 * LONG_LENGTH as u16];
    words(&mut bytes, &[0x7001, 2, ends[0], ends[1], ends[2]]);
    words(&mut bytes, &[99, 104]);
    words(&mut bytes, &[120; LONG_LENGTH]);

    for (at, value) in [modifiers, characters, states, terminators, sequences]
        .into_iter()
        .enumerate()
    {
        offset(&mut bytes, types[0] + 8 + at * 4, value);
    }
    offset(&mut bytes, types[1] + 8, modifiers);
    offset(&mut bytes, types[1] + 12, other_characters);
    bytes
}
