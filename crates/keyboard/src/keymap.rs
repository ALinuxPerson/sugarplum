//! The keyboard: which Mac key each Linux evdev key is, and what it types on a US layout.

use evdev::KeyCode;
use sugarplum_models::{EvdevCode, EventFlags, VirtualKeycode};

const ARROW_FLAGS: EventFlags = EventFlags::NUMERIC_PAD.union(EventFlags::SECONDARY_FN);

/// What an evdev key maps to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// The Big Sur virtual keycode.
    pub code: VirtualKeycode,
    /// The UTF-16 unit typed on a US layout without Shift, or 0.
    pub plain: u16,
    /// The UTF-16 unit typed on a US layout with Shift, or 0.
    pub shifted: u16,
    /// Whether it is a modifier key.
    pub modifier: bool,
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
            modifier: false,
            extra,
        }
    }

    const fn modifier(code: u16) -> Self {
        Self {
            modifier: true,
            ..Self::ordinary(code, 0, 0)
        }
    }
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

    (@key modifier($code:expr)) => {
        Key::modifier($code)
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
    KEY_BACKSPACE => ordinary(51, 127),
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
    KEY_LEFTCTRL => modifier(59),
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
    KEY_LEFTSHIFT => modifier(56),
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
    KEY_RIGHTSHIFT => modifier(60),
    KEY_KPASTERISK => flagged(67, b'*', EventFlags::NUMERIC_PAD),
    KEY_LEFTALT => modifier(58),
    KEY_SPACE => ordinary(49, b' '),
    KEY_CAPSLOCK => modifier(57),
    KEY_F1 => flagged(122, 0xf704, EventFlags::SECONDARY_FN),
    KEY_F2 => flagged(120, 0xf705, EventFlags::SECONDARY_FN),
    KEY_F3 => flagged(99, 0xf706, EventFlags::SECONDARY_FN),
    KEY_F4 => flagged(118, 0xf707, EventFlags::SECONDARY_FN),
    KEY_F5 => flagged(96, 0xf708, EventFlags::SECONDARY_FN),
    KEY_F6 => flagged(97, 0xf709, EventFlags::SECONDARY_FN),
    KEY_F7 => flagged(98, 0xf70a, EventFlags::SECONDARY_FN),
    KEY_F8 => flagged(100, 0xf70b, EventFlags::SECONDARY_FN),
    KEY_F9 => flagged(101, 0xf70c, EventFlags::SECONDARY_FN),
    KEY_F10 => flagged(109, 0xf70d, EventFlags::SECONDARY_FN),
    KEY_NUMLOCK => flagged(71, 27, EventFlags::NUMERIC_PAD),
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
    KEY_F11 => flagged(103, 0xf70e, EventFlags::SECONDARY_FN),
    KEY_F12 => flagged(111, 0xf70f, EventFlags::SECONDARY_FN),
    KEY_RO => ordinary(94, b'_'),
    KEY_HENKAN => ordinary(104, 0),
    KEY_MUHENKAN => ordinary(102, 0),
    KEY_KPENTER => flagged(76, 3, EventFlags::NUMERIC_PAD),
    KEY_RIGHTCTRL => modifier(62),
    KEY_KPSLASH => flagged(75, b'/', EventFlags::NUMERIC_PAD),
    KEY_RIGHTALT => modifier(61),
    KEY_HOME => flagged(115, 0xf729, EventFlags::SECONDARY_FN),
    KEY_UP => flagged(126, 0xf700, ARROW_FLAGS),
    KEY_PAGEUP => flagged(116, 0xf72c, EventFlags::SECONDARY_FN),
    KEY_LEFT => flagged(123, 0xf702, ARROW_FLAGS),
    KEY_RIGHT => flagged(124, 0xf703, ARROW_FLAGS),
    KEY_END => flagged(119, 0xf72b, EventFlags::SECONDARY_FN),
    KEY_DOWN => flagged(125, 0xf701, ARROW_FLAGS),
    KEY_PAGEDOWN => flagged(121, 0xf72d, EventFlags::SECONDARY_FN),
    KEY_INSERT => flagged(114, 0xf746, EventFlags::SECONDARY_FN),
    KEY_DELETE => flagged(117, 0xf728, EventFlags::SECONDARY_FN),
    KEY_KPEQUAL => flagged(81, b'=', EventFlags::NUMERIC_PAD),
    KEY_YEN => ordinary(93, b'\\', b'|'),
    KEY_LEFTMETA => modifier(55),
    KEY_RIGHTMETA => modifier(54),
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
        assert_eq!((a.modifier, a.extra), (false, EventFlags::empty()));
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
        let modifiers: Vec<(u32, u16)> = (0..=u32::from(KeyCode::KEY_RIGHTMETA.code()))
            .filter_map(|code| Some((code, Key::from_evdev(EvdevCode(code))?)))
            .filter(|(_, key)| key.modifier)
            .map(|(code, key)| (code, key.code.0))
            .collect();
        assert_eq!(
            modifiers,
            [
                (29, 59),
                (42, 56),
                (54, 60),
                (56, 58),
                (58, 57),
                (97, 62),
                (100, 61),
                (125, 55),
                (126, 54)
            ]
        );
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
