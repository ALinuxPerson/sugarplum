//! Linux evdev keycodes and their Big Sur virtual-key equivalents.

use evdev::KeyCode;
use sugarplum_models::Modifiers;
use sugarplum_sys::coregraphics::CGEventFlags;

// Device-dependent modifier flags from IOKit's hidsystem/IOLLEvent.h.
const NX_DEVICELCTLKEYMASK: CGEventFlags = CGEventFlags::from_bits_retain(0x0001);
const NX_DEVICELSHIFTKEYMASK: CGEventFlags = CGEventFlags::from_bits_retain(0x0002);
const NX_DEVICERSHIFTKEYMASK: CGEventFlags = CGEventFlags::from_bits_retain(0x0004);
const NX_DEVICELCMDKEYMASK: CGEventFlags = CGEventFlags::from_bits_retain(0x0008);
const NX_DEVICERCMDKEYMASK: CGEventFlags = CGEventFlags::from_bits_retain(0x0010);
const NX_DEVICELALTKEYMASK: CGEventFlags = CGEventFlags::from_bits_retain(0x0020);
const NX_DEVICERALTKEYMASK: CGEventFlags = CGEventFlags::from_bits_retain(0x0040);
const NX_DEVICERCTLKEYMASK: CGEventFlags = CGEventFlags::from_bits_retain(0x2000);

const ARROW_FLAGS: CGEventFlags = CGEventFlags::MaskNumericPad.union(CGEventFlags::MaskSecondaryFn);

/// `LMGetKbdType` for the ANSI keyboard the evdev table describes.
pub const KEYBOARD_TYPE: u8 = 40;

/// Map a WindowServer snapshot to Core Graphics flags.
pub fn modifier_flags(snapshot: Modifiers) -> CGEventFlags {
    let mut flags = CGEventFlags::MaskNonCoalesced;
    for (bit, flag, side) in [
        (
            Modifiers::LEFT_SHIFT,
            CGEventFlags::MaskShift,
            NX_DEVICELSHIFTKEYMASK,
        ),
        (
            Modifiers::RIGHT_SHIFT,
            CGEventFlags::MaskShift,
            NX_DEVICERSHIFTKEYMASK,
        ),
        (
            Modifiers::LEFT_CONTROL,
            CGEventFlags::MaskControl,
            NX_DEVICELCTLKEYMASK,
        ),
        (
            Modifiers::RIGHT_CONTROL,
            CGEventFlags::MaskControl,
            NX_DEVICERCTLKEYMASK,
        ),
        (
            Modifiers::LEFT_OPTION,
            CGEventFlags::MaskAlternate,
            NX_DEVICELALTKEYMASK,
        ),
        (
            Modifiers::RIGHT_OPTION,
            CGEventFlags::MaskAlternate,
            NX_DEVICERALTKEYMASK,
        ),
        (
            Modifiers::LEFT_COMMAND,
            CGEventFlags::MaskCommand,
            NX_DEVICELCMDKEYMASK,
        ),
        (
            Modifiers::RIGHT_COMMAND,
            CGEventFlags::MaskCommand,
            NX_DEVICERCMDKEYMASK,
        ),
    ] {
        if snapshot.contains(bit) {
            flags |= flag | side;
        }
    }
    if snapshot.contains(Modifiers::CAPS_LOCK) {
        flags |= CGEventFlags::MaskAlphaShift;
    }
    flags
}

/// What an evdev key maps to.
#[derive(Clone, Copy)]
pub struct Key {
    /// The Big Sur virtual keycode.
    pub code: u16,
    /// The character typed without Shift, or 0.
    pub plain: u16,
    /// The character typed with Shift, or 0.
    pub shifted: u16,
    /// Whether it is a modifier key.
    pub modifier: bool,
    /// Flags the key adds on the native path.
    pub extra: CGEventFlags,
}

impl Key {
    const fn ordinary(code: u16, plain: u16, shifted: u16) -> Self {
        Self::flagged(code, plain, shifted, CGEventFlags::empty())
    }

    const fn flagged(code: u16, plain: u16, shifted: u16, extra: CGEventFlags) -> Self {
        Self {
            code,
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
pub const KEYS: [Option<Key>; KEY_COUNT] = keymap! {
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
    KEY_KPASTERISK => flagged(67, b'*', CGEventFlags::MaskNumericPad),
    KEY_LEFTALT => modifier(58),
    KEY_SPACE => ordinary(49, b' '),
    KEY_CAPSLOCK => modifier(57),
    KEY_F1 => flagged(122, 0xf704, CGEventFlags::MaskSecondaryFn),
    KEY_F2 => flagged(120, 0xf705, CGEventFlags::MaskSecondaryFn),
    KEY_F3 => flagged(99, 0xf706, CGEventFlags::MaskSecondaryFn),
    KEY_F4 => flagged(118, 0xf707, CGEventFlags::MaskSecondaryFn),
    KEY_F5 => flagged(96, 0xf708, CGEventFlags::MaskSecondaryFn),
    KEY_F6 => flagged(97, 0xf709, CGEventFlags::MaskSecondaryFn),
    KEY_F7 => flagged(98, 0xf70a, CGEventFlags::MaskSecondaryFn),
    KEY_F8 => flagged(100, 0xf70b, CGEventFlags::MaskSecondaryFn),
    KEY_F9 => flagged(101, 0xf70c, CGEventFlags::MaskSecondaryFn),
    KEY_F10 => flagged(109, 0xf70d, CGEventFlags::MaskSecondaryFn),
    KEY_NUMLOCK => flagged(71, 27, CGEventFlags::MaskNumericPad),
    KEY_KP7 => flagged(89, b'7', CGEventFlags::MaskNumericPad),
    KEY_KP8 => flagged(91, b'8', CGEventFlags::MaskNumericPad),
    KEY_KP9 => flagged(92, b'9', CGEventFlags::MaskNumericPad),
    KEY_KPMINUS => flagged(78, b'-', CGEventFlags::MaskNumericPad),
    KEY_KP4 => flagged(86, b'4', CGEventFlags::MaskNumericPad),
    KEY_KP5 => flagged(87, b'5', CGEventFlags::MaskNumericPad),
    KEY_KP6 => flagged(88, b'6', CGEventFlags::MaskNumericPad),
    KEY_KPPLUS => flagged(69, b'+', CGEventFlags::MaskNumericPad),
    KEY_KP1 => flagged(83, b'1', CGEventFlags::MaskNumericPad),
    KEY_KP2 => flagged(84, b'2', CGEventFlags::MaskNumericPad),
    KEY_KP3 => flagged(85, b'3', CGEventFlags::MaskNumericPad),
    KEY_KP0 => flagged(82, b'0', CGEventFlags::MaskNumericPad),
    KEY_KPDOT => flagged(65, b'.', CGEventFlags::MaskNumericPad),
    KEY_102ND => ordinary(10, b'<', b'>'),
    KEY_F11 => flagged(103, 0xf70e, CGEventFlags::MaskSecondaryFn),
    KEY_F12 => flagged(111, 0xf70f, CGEventFlags::MaskSecondaryFn),
    KEY_RO => ordinary(94, b'_'),
    KEY_HENKAN => ordinary(104, 0),
    KEY_MUHENKAN => ordinary(102, 0),
    KEY_KPENTER => flagged(76, 3, CGEventFlags::MaskNumericPad),
    KEY_RIGHTCTRL => modifier(62),
    KEY_KPSLASH => flagged(75, b'/', CGEventFlags::MaskNumericPad),
    KEY_RIGHTALT => modifier(61),
    KEY_HOME => flagged(115, 0xf729, CGEventFlags::MaskSecondaryFn),
    KEY_UP => flagged(126, 0xf700, ARROW_FLAGS),
    KEY_PAGEUP => flagged(116, 0xf72c, CGEventFlags::MaskSecondaryFn),
    KEY_LEFT => flagged(123, 0xf702, ARROW_FLAGS),
    KEY_RIGHT => flagged(124, 0xf703, ARROW_FLAGS),
    KEY_END => flagged(119, 0xf72b, CGEventFlags::MaskSecondaryFn),
    KEY_DOWN => flagged(125, 0xf701, ARROW_FLAGS),
    KEY_PAGEDOWN => flagged(121, 0xf72d, CGEventFlags::MaskSecondaryFn),
    KEY_INSERT => flagged(114, 0xf746, CGEventFlags::MaskSecondaryFn),
    KEY_DELETE => flagged(117, 0xf728, CGEventFlags::MaskSecondaryFn),
    KEY_KPEQUAL => flagged(81, b'=', CGEventFlags::MaskNumericPad),
    KEY_YEN => ordinary(93, b'\\', b'|'),
    KEY_LEFTMETA => modifier(55),
    KEY_RIGHTMETA => modifier(54),
};
