//! The keyboard: which Mac key each Linux evdev key is, and what it types on a US layout.

use evdev::KeyCode;
use sugarplum_models::{EvdevCode, EventFlags, Modifiers, VirtualKeycode};

/// The character of Backspace.
const DELETE: u16 = 0x7f;

/// What an evdev key maps to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// The Big Sur virtual keycode.
    pub code: VirtualKeycode,
    /// The UTF-16 unit typed on a US layout without Shift, or 0.
    pub plain: u16,
    /// The UTF-16 unit typed on a US layout with Shift, or 0.
    pub shifted: u16,
    /// The modifier the key holds or, for Caps Lock, toggles. `None` if it is not a modifier key.
    pub modifier: Option<Modifiers>,
    /// Flags the key adds to its events.
    pub extra: EventFlags,
}

impl Key {
    /// The key with this evdev code. `None` for a code with no Mac key.
    #[must_use]
    pub fn from_evdev(code: EvdevCode) -> Option<Self> {
        *KEYS.get(usize::try_from(code.0).ok()?)?
    }

    /// The US character with Shift held or not and Caps Lock on or not, or 0. Caps Lock acts on letters only.
    #[must_use]
    pub fn us_character(&self, shift: bool, caps_lock: bool) -> u16 {
        let letter = (u16::from(b'a')..=u16::from(b'z')).contains(&self.plain);
        if shift ^ (caps_lock && letter) {
            self.shifted
        } else {
            self.plain
        }
    }

    const fn ordinary(code: u16, plain: u16, shifted: u16) -> Self {
        Self::flagged(code, plain, shifted, EventFlags::empty())
    }

    const fn flagged(code: u16, plain: u16, shifted: u16, extra: EventFlags) -> Self {
        Self {
            code: VirtualKeycode(code),
            plain,
            shifted,
            modifier: None,
            extra,
        }
    }

    const fn modifier(code: u16, modifier: Modifiers) -> Self {
        Self {
            modifier: Some(modifier),
            ..Self::ordinary(code, 0, 0)
        }
    }

    /// A key with a [`fixed_character`]. In `KEYS`, a code without one does not compile.
    const fn special(code: u16, extra: EventFlags) -> Self {
        let Some(character) = fixed_character(VirtualKeycode(code)) else {
            panic!("the key has no fixed character");
        };
        // Backspace has a character of its own, so it is no function key.
        let extra = if character == DELETE {
            extra
        } else {
            extra.union(EventFlags::SECONDARY_FN)
        };
        Self::flagged(code, character, character, extra)
    }
}

/// The character of a key that has the same one whatever the layout says, or `None`.
pub(crate) const fn fixed_character(code: VirtualKeycode) -> Option<u16> {
    // AppKit's characters for keys that type none (`NSUpArrowFunctionKey` and so on). F13 to F19 (0x69, 0x6b, 0x71, 0x6a,
    // 0x40, 0x4f and 0x50) have no evdev entry in `KEYS` yet.
    Some(match code.0 {
        0x33 => DELETE,
        0x40 => 0xf714,
        0x47 => 0xf739,
        0x4f => 0xf715,
        0x50 => 0xf716,
        0x60 => 0xf708,
        0x61 => 0xf709,
        0x62 => 0xf70a,
        0x63 => 0xf706,
        0x64 => 0xf70b,
        0x65 => 0xf70c,
        0x67 => 0xf70e,
        0x69 => 0xf710,
        0x6a => 0xf713,
        0x6b => 0xf711,
        0x6d => 0xf70d,
        0x6f => 0xf70f,
        0x71 => 0xf712,
        0x72 => 0xf746,
        0x73 => 0xf729,
        0x74 => 0xf72c,
        0x75 => 0xf728,
        0x76 => 0xf707,
        0x77 => 0xf72b,
        0x78 => 0xf705,
        0x79 => 0xf72d,
        0x7a => 0xf704,
        0x7b => 0xf702,
        0x7c => 0xf703,
        0x7d => 0xf701,
        0x7e => 0xf700,
        _ => return None,
    })
}

macro_rules! keymap {
    ($($key:ident => $kind:ident($($args:expr),*)),* $(,)?) => {{
        let mut entries = [None; KEY_COUNT];

        $(
            entries[KeyCode::$key.code() as usize] =
                Some(keymap!(@key $kind($($args),*)));
        )*

        entries
    }};

    (@key ordinary($code:expr, $ch:expr)) => {
        Key::ordinary($code, $ch as u16, $ch as u16)
    };

    (@key ordinary($code:expr, $ch:expr, $shift:expr)) => {
        Key::ordinary($code, $ch as u16, $shift as u16)
    };

    (@key modifier($code:expr, $modifier:expr)) => {
        Key::modifier($code, $modifier)
    };

    (@key special($code:expr)) => {
        Key::special($code, EventFlags::empty())
    };

    (@key special($code:expr, $flags:expr)) => {
        Key::special($code, $flags)
    };

    (@key flagged($code:expr, $ch:expr, $flags:expr)) => {
        Key::flagged($code, $ch as u16, $ch as u16, $flags)
    };

    (@key flagged($code:expr, $ch:expr, $shift:expr, $flags:expr)) => {
        Key::flagged($code, $ch as u16, $shift as u16, $flags)
    };
}

const KEY_COUNT: usize = KeyCode::KEY_RIGHTMETA.code() as usize + 1;
/// The keys, indexed by evdev code.
static KEYS: [Option<Key>; KEY_COUNT] = keymap! {
    KEY_ESC => ordinary(53, 27),
    KEY_1 => ordinary(18, b'1', b'!'),
    KEY_2 => ordinary(19, b'2', b'@'),
    KEY_3 => ordinary(20, b'3', b'#'),
    KEY_4 => ordinary(21, b'4', b'$'),
    KEY_5 => ordinary(23, b'5', b'%'),
    KEY_6 => ordinary(22, b'6', b'^'),
    KEY_7 => ordinary(26, b'7', b'&'),
    KEY_8 => ordinary(28, b'8', b'*'),
    KEY_9 => ordinary(25, b'9', b'('),
    KEY_0 => ordinary(29, b'0', b')'),
    KEY_MINUS => ordinary(27, b'-', b'_'),
    KEY_EQUAL => ordinary(24, b'=', b'+'),
    KEY_BACKSPACE => special(51),
    KEY_TAB => ordinary(48, 9),
    KEY_Q => ordinary(12, b'q', b'Q'),
    KEY_W => ordinary(13, b'w', b'W'),
    KEY_E => ordinary(14, b'e', b'E'),
    KEY_R => ordinary(15, b'r', b'R'),
    KEY_T => ordinary(17, b't', b'T'),
    KEY_Y => ordinary(16, b'y', b'Y'),
    KEY_U => ordinary(32, b'u', b'U'),
    KEY_I => ordinary(34, b'i', b'I'),
    KEY_O => ordinary(31, b'o', b'O'),
    KEY_P => ordinary(35, b'p', b'P'),
    KEY_LEFTBRACE => ordinary(33, b'[', b'{'),
    KEY_RIGHTBRACE => ordinary(30, b']', b'}'),
    KEY_ENTER => ordinary(36, 13),
    KEY_LEFTCTRL => modifier(59, Modifiers::LEFT_CONTROL),
    KEY_A => ordinary(0, b'a', b'A'),
    KEY_S => ordinary(1, b's', b'S'),
    KEY_D => ordinary(2, b'd', b'D'),
    KEY_F => ordinary(3, b'f', b'F'),
    KEY_G => ordinary(5, b'g', b'G'),
    KEY_H => ordinary(4, b'h', b'H'),
    KEY_J => ordinary(38, b'j', b'J'),
    KEY_K => ordinary(40, b'k', b'K'),
    KEY_L => ordinary(37, b'l', b'L'),
    KEY_SEMICOLON => ordinary(41, b';', b':'),
    KEY_APOSTROPHE => ordinary(39, b'\'', b'"'),
    KEY_GRAVE => ordinary(50, b'`', b'~'),
    KEY_LEFTSHIFT => modifier(56, Modifiers::LEFT_SHIFT),
    KEY_BACKSLASH => ordinary(42, b'\\', b'|'),
    KEY_Z => ordinary(6, b'z', b'Z'),
    KEY_X => ordinary(7, b'x', b'X'),
    KEY_C => ordinary(8, b'c', b'C'),
    KEY_V => ordinary(9, b'v', b'V'),
    KEY_B => ordinary(11, b'b', b'B'),
    KEY_N => ordinary(45, b'n', b'N'),
    KEY_M => ordinary(46, b'm', b'M'),
    KEY_COMMA => ordinary(43, b',', b'<'),
    KEY_DOT => ordinary(47, b'.', b'>'),
    KEY_SLASH => ordinary(44, b'/', b'?'),
    KEY_RIGHTSHIFT => modifier(60, Modifiers::RIGHT_SHIFT),
    KEY_KPASTERISK => flagged(67, b'*', EventFlags::NUMERIC_PAD),
    KEY_LEFTALT => modifier(58, Modifiers::LEFT_OPTION),
    KEY_SPACE => ordinary(49, b' '),
    KEY_CAPSLOCK => modifier(57, Modifiers::CAPS_LOCK),
    KEY_F1 => special(122),
    KEY_F2 => special(120),
    KEY_F3 => special(99),
    KEY_F4 => special(118),
    KEY_F5 => special(96),
    KEY_F6 => special(97),
    KEY_F7 => special(98),
    KEY_F8 => special(100),
    KEY_F9 => special(101),
    KEY_F10 => special(109),
    KEY_NUMLOCK => special(71, EventFlags::NUMERIC_PAD),
    KEY_KP7 => flagged(89, b'7', EventFlags::NUMERIC_PAD),
    KEY_KP8 => flagged(91, b'8', EventFlags::NUMERIC_PAD),
    KEY_KP9 => flagged(92, b'9', EventFlags::NUMERIC_PAD),
    KEY_KPMINUS => flagged(78, b'-', EventFlags::NUMERIC_PAD),
    KEY_KP4 => flagged(86, b'4', EventFlags::NUMERIC_PAD),
    KEY_KP5 => flagged(87, b'5', EventFlags::NUMERIC_PAD),
    KEY_KP6 => flagged(88, b'6', EventFlags::NUMERIC_PAD),
    KEY_KPPLUS => flagged(69, b'+', EventFlags::NUMERIC_PAD),
    KEY_KP1 => flagged(83, b'1', EventFlags::NUMERIC_PAD),
    KEY_KP2 => flagged(84, b'2', EventFlags::NUMERIC_PAD),
    KEY_KP3 => flagged(85, b'3', EventFlags::NUMERIC_PAD),
    KEY_KP0 => flagged(82, b'0', EventFlags::NUMERIC_PAD),
    KEY_KPDOT => flagged(65, b'.', EventFlags::NUMERIC_PAD),
    KEY_102ND => ordinary(10, b'<', b'>'),
    KEY_F11 => special(103),
    KEY_F12 => special(111),
    KEY_RO => ordinary(94, b'_'),
    KEY_HENKAN => ordinary(104, 0),
    KEY_MUHENKAN => ordinary(102, 0),
    KEY_KPENTER => flagged(76, 3, EventFlags::NUMERIC_PAD),
    KEY_RIGHTCTRL => modifier(62, Modifiers::RIGHT_CONTROL),
    KEY_KPSLASH => flagged(75, b'/', EventFlags::NUMERIC_PAD),
    KEY_RIGHTALT => modifier(61, Modifiers::RIGHT_OPTION),
    KEY_HOME => special(115),
    KEY_UP => special(126, EventFlags::NUMERIC_PAD),
    KEY_PAGEUP => special(116),
    KEY_LEFT => special(123, EventFlags::NUMERIC_PAD),
    KEY_RIGHT => special(124, EventFlags::NUMERIC_PAD),
    KEY_END => special(119),
    KEY_DOWN => special(125, EventFlags::NUMERIC_PAD),
    KEY_PAGEDOWN => special(121),
    KEY_INSERT => special(114),
    KEY_DELETE => special(117),
    KEY_KPEQUAL => flagged(81, b'=', EventFlags::NUMERIC_PAD),
    KEY_YEN => ordinary(93, b'\\', b'|'),
    KEY_LEFTMETA => modifier(55, Modifiers::LEFT_COMMAND),
    KEY_RIGHTMETA => modifier(54, Modifiers::RIGHT_COMMAND),
};

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> Key {
        Key::from_evdev(EvdevCode::from_key(code)).unwrap()
    }

    #[test]
    fn keys_have_their_virtual_keycodes_characters_and_flags() {
        // The codes are Carbon's `kVK_*`.
        let a = key(KeyCode::KEY_A);
        assert_eq!((a.code, a.plain, a.shifted), (VirtualKeycode(0), 97, 65));
        assert_eq!((a.modifier, a.extra), (None, EventFlags::empty()));
        let up = key(KeyCode::KEY_UP);
        assert_eq!((up.code, up.plain), (VirtualKeycode(126), 0xf700));
        assert_eq!(up.extra.bits(), 0xa0_0000);
        assert_eq!(key(KeyCode::KEY_F1).extra.bits(), 0x80_0000);
        assert_eq!(key(KeyCode::KEY_KP5).extra.bits(), 0x20_0000);
        assert_eq!(Key::from_evdev(EvdevCode(0)), None);
        assert_eq!(Key::from_evdev(EvdevCode(9999)), None);
        assert_eq!(Key::from_evdev(EvdevCode(u32::MAX)), None);
    }

    #[test]
    fn the_modifier_keys_are_the_nine_that_change_the_flags() {
        let modifiers: Vec<(u32, u16, Modifiers)> = (0..=u32::from(KeyCode::KEY_RIGHTMETA.code()))
            .filter_map(|code| {
                let key = Key::from_evdev(EvdevCode(code))?;
                Some((code, key.code.0, key.modifier?))
            })
            .collect();
        assert_eq!(
            modifiers,
            [
                (29, 59, Modifiers::LEFT_CONTROL),
                (42, 56, Modifiers::LEFT_SHIFT),
                (54, 60, Modifiers::RIGHT_SHIFT),
                (56, 58, Modifiers::LEFT_OPTION),
                (58, 57, Modifiers::CAPS_LOCK),
                (97, 62, Modifiers::RIGHT_CONTROL),
                (100, 61, Modifiers::RIGHT_OPTION),
                (125, 55, Modifiers::LEFT_COMMAND),
                (126, 54, Modifiers::RIGHT_COMMAND)
            ]
        );
    }

    #[test]
    fn keys_with_a_fixed_character_carry_it_and_the_fn_flag() {
        let num_lock = key(KeyCode::KEY_NUMLOCK);
        assert_eq!((num_lock.plain, num_lock.shifted), (0xf739, 0xf739));
        assert_eq!(num_lock.extra.bits(), 0xa0_0000);
        let backspace = key(KeyCode::KEY_BACKSPACE);
        assert_eq!(
            (backspace.plain, backspace.extra),
            (127, EventFlags::empty())
        );
        let mut fixed = 0;
        for key in KEYS.iter().flatten() {
            let Some(character) = fixed_character(key.code) else {
                continue;
            };
            fixed += 1;
            assert_eq!((key.plain, key.shifted), (character, character), "{key:?}");
            assert_eq!(
                key.extra.contains(EventFlags::SECONDARY_FN),
                key.code != backspace.code,
                "{key:?}"
            );
        }
        // Backspace, F1 to F12, Num Lock, four arrows and six navigation keys.
        assert_eq!(fixed, 24);
    }

    #[test]
    fn caps_lock_turns_letters_only_and_shift_undoes_it() {
        let a = key(KeyCode::KEY_A);
        let typed =
            [(false, false), (true, false), (false, true), (true, true)].map(|(shift, caps)| {
                (
                    a.us_character(shift, caps),
                    key(KeyCode::KEY_1).us_character(shift, caps),
                )
            });
        let ascii = |letter, digit| (u16::from(letter), u16::from(digit));
        assert_eq!(
            typed,
            [
                ascii(b'a', b'1'),
                ascii(b'A', b'!'),
                ascii(b'A', b'1'),
                ascii(b'a', b'!')
            ]
        );
    }
}
