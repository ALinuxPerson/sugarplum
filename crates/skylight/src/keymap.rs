//! Linux evdev keycodes and their Big Sur virtual-key equivalents.

use sugarplum_models::Modifiers;
use sugarplum_models::env::skylight::EventPath;

/// `CGEventFlags` bit for Caps Lock.
pub const CAPS: u64 = 0x0001_0000;
/// `CGEventFlags` bit for Shift.
pub const SHIFT: u64 = 0x0002_0000;
/// `CGEventFlags` bit for Control.
pub const CONTROL: u64 = 0x0004_0000;
/// `CGEventFlags` bit for Option.
pub const OPTION: u64 = 0x0008_0000;
/// `CGEventFlags` bit for Command.
pub const COMMAND: u64 = 0x0010_0000;

/// `LMGetKbdType` for the ANSI keyboard the evdev table describes.
pub const KEYBOARD_TYPE: u8 = 40;

/// Map a WindowServer snapshot to Core Graphics flags. Direct AppKit events use
/// only the original device-independent Shift, Control, Option and Command flags.
pub fn modifier_flags(snapshot: Modifiers, path: EventPath) -> u64 {
    let native = path == EventPath::Native;
    let mut flags = if native { 0x100 } else { 0 };
    for (bit, flag, side) in [
        (Modifiers::LEFT_SHIFT, SHIFT, 0x0002),
        (Modifiers::RIGHT_SHIFT, SHIFT, 0x0004),
        (Modifiers::LEFT_CONTROL, CONTROL, 0x0001),
        (Modifiers::RIGHT_CONTROL, CONTROL, 0x2000),
        (Modifiers::LEFT_OPTION, OPTION, 0x0020),
        (Modifiers::RIGHT_OPTION, OPTION, 0x0040),
        (Modifiers::LEFT_COMMAND, COMMAND, 0x0008),
        (Modifiers::RIGHT_COMMAND, COMMAND, 0x0010),
    ] {
        if snapshot.contains(bit) {
            flags |= flag | if native { side } else { 0 };
        }
    }
    if native && snapshot.contains(Modifiers::CAPS_LOCK) {
        flags |= CAPS;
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
    pub extra: u64,
    /// Whether only the native path carries the key.
    pub native_only: bool,
}

impl Key {
    const fn ordinary(code: u16, plain: u16, shifted: u16) -> Self {
        Self::flagged(code, plain, shifted, 0)
    }

    const fn flagged(code: u16, plain: u16, shifted: u16, extra: u64) -> Self {
        Self {
            code,
            plain,
            shifted,
            modifier: false,
            extra,
            native_only: false,
        }
    }

    const fn native(code: u16, plain: u16, shifted: u16, extra: u64) -> Self {
        Self {
            native_only: true,
            ..Self::flagged(code, plain, shifted, extra)
        }
    }

    const fn modifier(code: u16) -> Self {
        Self {
            modifier: true,
            ..Self::ordinary(code, 0, 0)
        }
    }
}

const KEY_COUNT: usize = 127;
/// The keys, indexed by evdev code.
pub const KEYS: [Option<Key>; KEY_COUNT] = {
    let mut entries = [None; KEY_COUNT];
    entries[1] = Some(Key::ordinary(53, 27, 27));
    entries[2] = Some(Key::ordinary(18, b'1' as u16, b'!' as u16));
    entries[3] = Some(Key::ordinary(19, b'2' as u16, b'@' as u16));
    entries[4] = Some(Key::ordinary(20, b'3' as u16, b'#' as u16));
    entries[5] = Some(Key::ordinary(21, b'4' as u16, b'$' as u16));
    entries[6] = Some(Key::ordinary(23, b'5' as u16, b'%' as u16));
    entries[7] = Some(Key::ordinary(22, b'6' as u16, b'^' as u16));
    entries[8] = Some(Key::ordinary(26, b'7' as u16, b'&' as u16));
    entries[9] = Some(Key::ordinary(28, b'8' as u16, b'*' as u16));
    entries[10] = Some(Key::ordinary(25, b'9' as u16, b'(' as u16));
    entries[11] = Some(Key::ordinary(29, b'0' as u16, b')' as u16));
    entries[12] = Some(Key::ordinary(27, b'-' as u16, b'_' as u16));
    entries[13] = Some(Key::ordinary(24, b'=' as u16, b'+' as u16));
    entries[14] = Some(Key::ordinary(51, 127, 127));
    entries[15] = Some(Key::ordinary(48, 9, 9));
    entries[16] = Some(Key::ordinary(12, b'q' as u16, b'Q' as u16));
    entries[17] = Some(Key::ordinary(13, b'w' as u16, b'W' as u16));
    entries[18] = Some(Key::ordinary(14, b'e' as u16, b'E' as u16));
    entries[19] = Some(Key::ordinary(15, b'r' as u16, b'R' as u16));
    entries[20] = Some(Key::ordinary(17, b't' as u16, b'T' as u16));
    entries[21] = Some(Key::ordinary(16, b'y' as u16, b'Y' as u16));
    entries[22] = Some(Key::ordinary(32, b'u' as u16, b'U' as u16));
    entries[23] = Some(Key::ordinary(34, b'i' as u16, b'I' as u16));
    entries[24] = Some(Key::ordinary(31, b'o' as u16, b'O' as u16));
    entries[25] = Some(Key::ordinary(35, b'p' as u16, b'P' as u16));
    entries[26] = Some(Key::ordinary(33, b'[' as u16, b'{' as u16));
    entries[27] = Some(Key::ordinary(30, b']' as u16, b'}' as u16));
    entries[28] = Some(Key::ordinary(36, 13, 13));
    entries[29] = Some(Key::modifier(59));
    entries[30] = Some(Key::ordinary(0, b'a' as u16, b'A' as u16));
    entries[31] = Some(Key::ordinary(1, b's' as u16, b'S' as u16));
    entries[32] = Some(Key::ordinary(2, b'd' as u16, b'D' as u16));
    entries[33] = Some(Key::ordinary(3, b'f' as u16, b'F' as u16));
    entries[34] = Some(Key::ordinary(5, b'g' as u16, b'G' as u16));
    entries[35] = Some(Key::ordinary(4, b'h' as u16, b'H' as u16));
    entries[36] = Some(Key::ordinary(38, b'j' as u16, b'J' as u16));
    entries[37] = Some(Key::ordinary(40, b'k' as u16, b'K' as u16));
    entries[38] = Some(Key::ordinary(37, b'l' as u16, b'L' as u16));
    entries[39] = Some(Key::ordinary(41, b';' as u16, b':' as u16));
    entries[40] = Some(Key::ordinary(39, b'\'' as u16, b'"' as u16));
    entries[41] = Some(Key::ordinary(50, b'`' as u16, b'~' as u16));
    entries[42] = Some(Key::modifier(56));
    entries[43] = Some(Key::ordinary(42, b'\\' as u16, b'|' as u16));
    entries[44] = Some(Key::ordinary(6, b'z' as u16, b'Z' as u16));
    entries[45] = Some(Key::ordinary(7, b'x' as u16, b'X' as u16));
    entries[46] = Some(Key::ordinary(8, b'c' as u16, b'C' as u16));
    entries[47] = Some(Key::ordinary(9, b'v' as u16, b'V' as u16));
    entries[48] = Some(Key::ordinary(11, b'b' as u16, b'B' as u16));
    entries[49] = Some(Key::ordinary(45, b'n' as u16, b'N' as u16));
    entries[50] = Some(Key::ordinary(46, b'm' as u16, b'M' as u16));
    entries[51] = Some(Key::ordinary(43, b',' as u16, b'<' as u16));
    entries[52] = Some(Key::ordinary(47, b'.' as u16, b'>' as u16));
    entries[53] = Some(Key::ordinary(44, b'/' as u16, b'?' as u16));
    entries[54] = Some(Key::modifier(60));
    entries[55] = Some(Key::flagged(67, b'*' as u16, b'*' as u16, 0x200000));
    entries[56] = Some(Key::modifier(58));
    entries[57] = Some(Key::ordinary(49, b' ' as u16, b' ' as u16));
    entries[58] = Some(Key {
        native_only: true,
        ..Key::modifier(57)
    });
    entries[59] = Some(Key::native(122, 0xf704, 0xf704, 0x800000));
    entries[60] = Some(Key::native(120, 0xf705, 0xf705, 0x800000));
    entries[61] = Some(Key::native(99, 0xf706, 0xf706, 0x800000));
    entries[62] = Some(Key::native(118, 0xf707, 0xf707, 0x800000));
    entries[63] = Some(Key::native(96, 0xf708, 0xf708, 0x800000));
    entries[64] = Some(Key::native(97, 0xf709, 0xf709, 0x800000));
    entries[65] = Some(Key::native(98, 0xf70a, 0xf70a, 0x800000));
    entries[66] = Some(Key::native(100, 0xf70b, 0xf70b, 0x800000));
    entries[67] = Some(Key::native(101, 0xf70c, 0xf70c, 0x800000));
    entries[68] = Some(Key::native(109, 0xf70d, 0xf70d, 0x800000));
    entries[69] = Some(Key::native(71, 27, 27, 0x200000));
    entries[71] = Some(Key::flagged(89, b'7' as u16, b'7' as u16, 0x200000));
    entries[72] = Some(Key::flagged(91, b'8' as u16, b'8' as u16, 0x200000));
    entries[73] = Some(Key::flagged(92, b'9' as u16, b'9' as u16, 0x200000));
    entries[74] = Some(Key::flagged(78, b'-' as u16, b'-' as u16, 0x200000));
    entries[75] = Some(Key::flagged(86, b'4' as u16, b'4' as u16, 0x200000));
    entries[76] = Some(Key::flagged(87, b'5' as u16, b'5' as u16, 0x200000));
    entries[77] = Some(Key::flagged(88, b'6' as u16, b'6' as u16, 0x200000));
    entries[78] = Some(Key::flagged(69, b'+' as u16, b'+' as u16, 0x200000));
    entries[79] = Some(Key::flagged(83, b'1' as u16, b'1' as u16, 0x200000));
    entries[80] = Some(Key::flagged(84, b'2' as u16, b'2' as u16, 0x200000));
    entries[81] = Some(Key::flagged(85, b'3' as u16, b'3' as u16, 0x200000));
    entries[82] = Some(Key::flagged(82, b'0' as u16, b'0' as u16, 0x200000));
    entries[83] = Some(Key::flagged(65, b'.' as u16, b'.' as u16, 0x200000));
    entries[86] = Some(Key::native(10, b'<' as u16, b'>' as u16, 0));
    entries[87] = Some(Key::native(103, 0xf70e, 0xf70e, 0x800000));
    entries[88] = Some(Key::native(111, 0xf70f, 0xf70f, 0x800000));
    entries[89] = Some(Key::native(94, b'_' as u16, b'_' as u16, 0));
    entries[92] = Some(Key::native(104, 0, 0, 0));
    entries[94] = Some(Key::native(102, 0, 0, 0));
    entries[96] = Some(Key::flagged(76, 3, 3, 0x200000));
    entries[97] = Some(Key::modifier(62));
    entries[98] = Some(Key::flagged(75, b'/' as u16, b'/' as u16, 0x200000));
    entries[100] = Some(Key::modifier(61));
    entries[102] = Some(Key::native(115, 0xf729, 0xf729, 0x800000));
    entries[103] = Some(Key::flagged(126, 0xf700, 0xf700, 0xa00000));
    entries[104] = Some(Key::native(116, 0xf72c, 0xf72c, 0x800000));
    entries[105] = Some(Key::flagged(123, 0xf702, 0xf702, 0xa00000));
    entries[106] = Some(Key::flagged(124, 0xf703, 0xf703, 0xa00000));
    entries[107] = Some(Key::native(119, 0xf72b, 0xf72b, 0x800000));
    entries[108] = Some(Key::flagged(125, 0xf701, 0xf701, 0xa00000));
    entries[109] = Some(Key::native(121, 0xf72d, 0xf72d, 0x800000));
    entries[110] = Some(Key::native(114, 0xf746, 0xf746, 0x800000));
    entries[111] = Some(Key::flagged(117, 0xf728, 0xf728, 0x800000));
    entries[117] = Some(Key::flagged(81, b'=' as u16, b'=' as u16, 0x200000));
    entries[124] = Some(Key::native(93, b'\\' as u16, b'|' as u16, 0));
    entries[125] = Some(Key::modifier(55));
    entries[126] = Some(Key::modifier(54));
    entries
};
