//! Reading `uchr` keyboard layouts: every feature of the format on a made-up layout, and damaged ones.
//!
//! What the made-up layout types was checked once against `UCKeyTranslate` of macOS 27.2. `key_layouts.rs` compares real
//! layouts on every run on a Mac.

#[path = "support/synthetic_layout.rs"]
mod synthetic_layout;

use sugarplum_models::{EventFlags, KeyAction, KeyboardType, VirtualKeycode};
use sugarplum_windowserver_base::uchr::{
    CarbonModifiers, DeadKeyState, Keystroke, Layout, LayoutError, TranslateError,
};
use synthetic_layout::{
    A, BACKSPACE, DAMAGED, DEAD, E, KEYS, LITERAL, LONG, LONG_LENGTH, Q, SEQUENCE, SILENT, TAB, U,
    synthetic_layout,
};

const NONE: CarbonModifiers = CarbonModifiers::empty();
const SHIFT: CarbonModifiers = CarbonModifiers::SHIFT;
const OPTION: CarbonModifiers = CarbonModifiers::OPTION;
const ANSI: KeyboardType = KeyboardType(40);
const ISO: KeyboardType = KeyboardType(41);

/// A keyboard that keeps its dead-key state from one key to the next.
struct Keyboard {
    layout: Layout,
    state: DeadKeyState,
}

impl Keyboard {
    fn new() -> Self {
        Self {
            layout: Layout::parse(&synthetic_layout()).unwrap(),
            state: DeadKeyState::default(),
        }
    }

    fn key(&mut self, key: Keystroke) -> Result<Vec<u16>, TranslateError> {
        let mut buffer = [0; 40];
        let length = self.layout.translate(key, &mut self.state, &mut buffer)?;
        Ok(buffer[..length].to_vec())
    }

    /// Press a key on an ANSI keyboard: what it types, and the dead-key state after it.
    fn press(&mut self, code: u16, modifiers: CarbonModifiers) -> (Vec<u16>, u32) {
        let text = self.key(stroke(code, modifiers)).unwrap();
        (text, self.state.0)
    }
}

const fn stroke(code: u16, modifiers: CarbonModifiers) -> Keystroke {
    Keystroke {
        code: VirtualKeycode(code),
        action: KeyAction::Down,
        modifiers,
        keyboard_type: ANSI,
        dead_keys: true,
    }
}

#[test]
fn modifiers_choose_the_character_table() {
    let mut keyboard = Keyboard::new();
    let caps_lock = CarbonModifiers::CAPS_LOCK;
    let control = CarbonModifiers::CONTROL;
    for (code, modifiers, text) in [
        (A, NONE, 97),
        (A, SHIFT, 65),
        (A, caps_lock, 65),
        (A, SHIFT | caps_lock, 65),
        (A, OPTION, 0xe5),
        (A, control, 1),
        // The layout does not list Control with others, so its default table (Control's) is used.
        (A, control | SHIFT, 1),
        (A, CarbonModifiers::COMMAND, 97),
        (Q, NONE, 113),
        (Q, control, 17),
        (TAB, NONE, 9),
        (BACKSPACE, SHIFT, 8),
        // This would be sequence 5 if there were that many.
        (LITERAL, NONE, 0x8005),
    ] {
        assert_eq!(
            keyboard.press(code, modifiers),
            (vec![text], 0),
            "key {code} with {modifiers:?}"
        );
    }
    for code in [SILENT, KEYS, 127, 128, 200, u16::MAX] {
        assert_eq!(keyboard.press(code, NONE), (vec![], 0), "key {code}");
    }
}

#[test]
fn event_flags_become_the_modifiers_of_a_layout() {
    for (flags, modifiers) in [
        (0, 0),
        (0x10_0008, 1),
        (0x2_0002, 2),
        (0x1_0000, 4),
        (0x8_0020, 8),
        (0x4_0001, 16),
        (0xbf_0000, 31),
        (0xa0_0000, 0),
    ] {
        let flags = EventFlags::from_bits_retain(flags);
        assert_eq!(CarbonModifiers::from(flags).bits(), modifiers, "{flags:?}");
    }
}

#[test]
fn a_dead_key_waits_and_combines_with_the_next_key() {
    let mut keyboard = Keyboard::new();
    assert_eq!(keyboard.press(DEAD, NONE), (vec![], 1));
    // The high half keeps the state the key started from.
    assert_eq!(keyboard.press(A, NONE), (vec![0xe1], 0x1_0000));
    assert_eq!(keyboard.press(A, NONE), (vec![97], 0));
    assert_eq!(keyboard.press(DEAD, SHIFT), (vec![], 2));
    assert_eq!(keyboard.press(A, NONE), (vec![0xe0], 0x2_0000));
}

#[test]
fn a_range_entry_steps_the_text_and_the_next_state() {
    let mut keyboard = Keyboard::new();
    for (state, after) in [
        (1, (vec![0x200], 0x1_0000)),
        (2, (vec![0x202], 0x2_0000)),
        // No text, which is not stepped, and a next state, which is.
        (3, (vec![], 0x3_000a)),
        (4, (vec![], 0x4_000d)),
        // Past the last range: state 5 has no terminator, so only the key's own character is left.
        (5, (vec![101], 0)),
    ] {
        keyboard.state = DeadKeyState(state);
        assert_eq!(keyboard.press(E, NONE), after, "state {state}");
    }
}

#[test]
fn a_key_that_does_not_combine_is_typed_after_the_dead_key() {
    let mut keyboard = Keyboard::new();
    keyboard.press(DEAD, NONE);
    // A plain character.
    assert_eq!(keyboard.press(Q, NONE), (vec![0xb4, 113], 0));
    // Another dead key: the first is typed and the second waits.
    keyboard.press(DEAD, NONE);
    assert_eq!(keyboard.press(DEAD, SHIFT), (vec![0xb4], 2));
    // A key that types nothing.
    assert_eq!(keyboard.press(SILENT, NONE), (vec![0x60], 0));
    // A state whose terminator is a sequence, reached through a key that types and stays dead.
    keyboard.press(DEAD, NONE);
    assert_eq!(keyboard.press(U, NONE), (vec![0x250], 0x1_0003));
    assert_eq!(keyboard.press(Q, NONE), (vec![99, 104, 113], 0));
    // A state with no terminator.
    assert_eq!(keyboard.press(DEAD, OPTION), (vec![], 4));
    assert_eq!(keyboard.press(Q, NONE), (vec![113], 0));
}

#[test]
fn a_dead_key_types_itself_without_dead_keys_and_when_it_goes_up() {
    let mut keyboard = Keyboard::new();
    let plain = Keystroke {
        dead_keys: false,
        ..stroke(DEAD, NONE)
    };
    let up = Keystroke {
        action: KeyAction::Up,
        ..stroke(DEAD, NONE)
    };
    for key in [plain, up] {
        assert_eq!(keyboard.key(key), Ok(vec![0xb4]));
        assert_eq!(keyboard.state.0, 0);
    }
    // The release of a dead key ends the wait its press began.
    keyboard.press(DEAD, NONE);
    assert_eq!(keyboard.key(up), Ok(vec![0xb4]));
    assert_eq!(keyboard.state.0, 0);
}

#[test]
fn an_autorepeat_types_what_the_press_typed() {
    let mut keyboard = Keyboard::new();
    keyboard.press(DEAD, NONE);
    keyboard.press(A, NONE);
    let repeat = Keystroke {
        action: KeyAction::AutoRepeat,
        ..stroke(A, NONE)
    };
    for _ in 0..3 {
        assert_eq!(keyboard.key(repeat), Ok(vec![0xe1]));
        assert_eq!(keyboard.state.0, 0x1_0000);
    }
    assert_eq!(keyboard.press(A, NONE), (vec![97], 0));
}

#[test]
fn sequences_are_typed_whole_or_fill_the_buffer() {
    let mut keyboard = Keyboard::new();
    assert_eq!(keyboard.press(SEQUENCE, NONE), (vec![99, 104], 0));
    assert_eq!(keyboard.press(LONG, NONE), (vec![120; LONG_LENGTH], 0));
    let translate = |code, state: &mut DeadKeyState, buffer: &mut [u16]| {
        keyboard.layout.translate(stroke(code, NONE), state, buffer)
    };
    let mut state = DeadKeyState(1);
    let mut short = [0; 20];
    assert_eq!(
        translate(LONG, &mut state, &mut short),
        Err(TranslateError::BufferTooSmall)
    );
    assert_eq!((short[0], &short[1..]), (0xb4, &[120; 19][..]));
    assert_eq!(state, DeadKeyState(1), "an error leaves the state");
    let mut one = [0];
    assert_eq!(
        translate(SEQUENCE, &mut DeadKeyState::default(), &mut one),
        Err(TranslateError::BufferTooSmall)
    );
    assert_eq!(one, [99]);
    assert_eq!(
        translate(Q, &mut DeadKeyState::default(), &mut []),
        Err(TranslateError::BufferTooSmall)
    );
    // Nothing fits anywhere.
    assert_eq!(
        translate(SILENT, &mut DeadKeyState::default(), &mut []),
        Ok(0)
    );
}

#[test]
fn the_keyboard_type_chooses_the_tables() {
    let mut keyboard = Keyboard::new();
    let mut typed = |keyboard_type, code| {
        keyboard.key(Keystroke {
            keyboard_type,
            ..stroke(code, NONE)
        })
    };
    // Apple's types count as ANSI, ISO, JIS in turn; the layout has tables for ISO (205) and JIS (206).
    for iso_or_jis in [ISO.0, 42, 32, 33, 191, 192, 205, 206].map(KeyboardType) {
        assert_eq!(typed(iso_or_jis, A), Ok(vec![122]), "{iso_or_jis}");
    }
    // No other type is listed, so the first entry counts.
    for other in [ANSI.0, 46, 31, 193, 0, 30, 194, 204, 207, u32::MAX].map(KeyboardType) {
        assert_eq!(typed(other, A), Ok(vec![97]), "{other}");
    }
    // Those tables come without sequences, so an index is a character.
    assert_eq!(typed(ISO, SEQUENCE), Ok(vec![0x8000]));
}

#[test]
fn a_key_with_a_missing_state_record_is_an_error_and_others_work() {
    let mut keyboard = Keyboard::new();
    assert_eq!(
        keyboard.key(stroke(DAMAGED, NONE)),
        Err(TranslateError::Layout(LayoutError::NoStateRecord(63)))
    );
    assert_eq!(keyboard.press(Q, NONE), (vec![113], 0));
}

#[test]
fn bytes_that_are_no_layout_are_refused() {
    let format = |bytes: &[u8]| Layout::parse(bytes).unwrap_err();
    assert!(matches!(format(&[]), LayoutError::PastEnd { at: 0, .. }));
    assert!(matches!(
        format(&[0; 5032]),
        LayoutError::Format {
            at: 0,
            format: 0,
            ..
        }
    ));
    let mut none = synthetic_layout();
    none[8] = 0;
    assert_eq!(format(&none), LayoutError::NoKeyboardTypes);
    let mut many = synthetic_layout();
    many[8..12].fill(0xff);
    assert!(matches!(format(&many), LayoutError::PastEnd { at: 12, .. }));
}

/// Translate many keys with a layout that may be damaged. Whatever it types has to fit the buffer.
fn exercise(bytes: &[u8]) -> bool {
    let Ok(layout) = Layout::parse(bytes) else {
        return false;
    };
    let codes = [
        A,
        E,
        Q,
        U,
        DEAD,
        SEQUENCE,
        LONG,
        LITERAL,
        SILENT,
        DAMAGED,
        TAB,
        KEYS,
        u16::MAX,
    ];
    for code in codes {
        for modifiers in [NONE, SHIFT, OPTION, CarbonModifiers::all()] {
            for state in [0, 1, 3, 4, 0xffff, 0x1_0000, u32::MAX] {
                for (action, keyboard_type, dead_keys) in [
                    (KeyAction::Down, ANSI, true),
                    (KeyAction::Up, ANSI, true),
                    (KeyAction::AutoRepeat, ISO, false),
                ] {
                    let key = Keystroke {
                        code: VirtualKeycode(code),
                        action,
                        modifiers,
                        keyboard_type,
                        dead_keys,
                    };
                    let mut buffer = [0; 20];
                    let typed = layout.translate(key, &mut DeadKeyState(state), &mut buffer);
                    assert!(typed.is_err() || typed.is_ok_and(|length| length <= buffer.len()));
                }
            }
        }
    }
    true
}

#[test]
fn a_layout_cut_anywhere_does_no_harm() {
    let bytes = synthetic_layout();
    let readable = (0..bytes.len())
        .filter(|&length| exercise(&bytes[..length]))
        .count();
    // Only the end of the last sequence can go without parsing noticing.
    assert_eq!(readable, 2 * (LONG_LENGTH + 2));
    assert!(exercise(&bytes));
}

#[test]
fn a_layout_with_any_byte_or_word_changed_does_no_harm() {
    let bytes = synthetic_layout();
    let mut readable = 0;
    let mut try_with = |at: usize, value: &[u8]| {
        let mut changed = bytes.clone();
        let end = changed.len().min(at + value.len());
        changed[at..end].copy_from_slice(&value[..end - at]);
        readable += u32::from(exercise(&changed));
    };
    for at in 0..bytes.len() {
        for value in [0, 1, 0x40, 0x7f, 0x80, 0xff] {
            try_with(at, &[value]);
        }
        try_with(at, &[bytes[at] ^ 0x04]);
        if at % 2 == 0 {
            for word in [0, 0x4001, 0x7fff, 0x8000, 0xfffe, 0xffff_u16] {
                try_with(at, &word.to_le_bytes());
            }
        }
        if at % 4 == 0 {
            for word in [bytes.len() as u32 - 1, 0x7fff_ffff, u32::MAX] {
                try_with(at, &word.to_le_bytes());
            }
        }
    }
    // Most changes are in the character tables, which are read only when a key reaches them.
    assert!(readable > 1000, "{readable}");
}
