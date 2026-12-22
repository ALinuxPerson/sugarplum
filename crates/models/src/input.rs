//! Keyboard and pointer state shared by WindowServer and SkyLight.

use evdev::KeyCode;
use num_enum::{IntoPrimitive, TryFromPrimitive};

use crate::id::newtype;

/// XKB key codes are the evdev code plus this.
const XKB_OFFSET: u32 = 8;

/// The evdev code of the left button (`BTN_LEFT`).
const BTN_LEFT: u32 = KeyCode::BTN_LEFT.code() as u32;

newtype! {
    /// A Linux evdev code, naming a key or a button.
    EvdevCode(u32)
}
newtype! {
    /// An XKB keycode, which is the evdev code plus 8.
    XkbKeycode(u32)
}

impl EvdevCode {
    /// A named Linux input code.
    pub const fn from_key(code: KeyCode) -> Self {
        Self(code.code() as u32)
    }

    /// The XKB code under the evdev keymap.
    pub const fn xkb(self) -> XkbKeycode {
        XkbKeycode(self.0 + XKB_OFFSET)
    }
}

impl XkbKeycode {
    /// The evdev code of this key. `None` below the XKB range.
    pub const fn evdev(self) -> Option<EvdevCode> {
        match self.0.checked_sub(XKB_OFFSET) {
            Some(code) => Some(EvdevCode(code)),
            None => None,
        }
    }
}

impl From<EvdevCode> for XkbKeycode {
    fn from(code: EvdevCode) -> Self {
        code.xkb()
    }
}

bitflags::bitflags! {
    /// The session's modifier keys. Keyboard and pointer events carry the state
    /// after the event.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Modifiers: u32 {
        /// Caps Lock is on.
        const CAPS_LOCK = 1;
        /// The left Shift key is held.
        const LEFT_SHIFT = 1 << 1;
        /// The right Shift key is held.
        const RIGHT_SHIFT = 1 << 2;
        /// The left Control key is held.
        const LEFT_CONTROL = 1 << 3;
        /// The right Control key is held.
        const RIGHT_CONTROL = 1 << 4;
        /// The left Option key is held.
        const LEFT_OPTION = 1 << 5;
        /// The right Option key is held.
        const RIGHT_OPTION = 1 << 6;
        /// The left Command key is held.
        const LEFT_COMMAND = 1 << 7;
        /// The right Command key is held.
        const RIGHT_COMMAND = 1 << 8;
    }
}

/// `LMGetKbdType` for the ANSI keyboard the evdev tables describe. A real Mac ANSI keyboard reports 40; the
/// reference VM's posted events carried 46, the default event source's.
pub const KEYBOARD_TYPE: u8 = 40;

// Event flag bits, from Quartz's `CGEventFlags` and IOKit's `hidsystem/IOLLEvent.h` (the `NX_DEVICE*` masks).
const FLAG_ALPHA_SHIFT: u32 = 0x1_0000;
const FLAG_SHIFT: u32 = 0x2_0000;
const FLAG_CONTROL: u32 = 0x4_0000;
const FLAG_ALTERNATE: u32 = 0x8_0000;
const FLAG_COMMAND: u32 = 0x10_0000;
const NX_DEVICELCTLKEYMASK: u32 = 0x0001;
const NX_DEVICELSHIFTKEYMASK: u32 = 0x0002;
const NX_DEVICERSHIFTKEYMASK: u32 = 0x0004;
const NX_DEVICELCMDKEYMASK: u32 = 0x0008;
const NX_DEVICERCMDKEYMASK: u32 = 0x0010;
const NX_DEVICELALTKEYMASK: u32 = 0x0020;
const NX_DEVICERALTKEYMASK: u32 = 0x0040;
const NX_DEVICERCTLKEYMASK: u32 = 0x2000;

impl Modifiers {
    /// The modifier part of an event's flags word as Big Sur carries it: the device-independent masks (Shift,
    /// Control, Option, Command, Caps Lock) and the device-dependent bit of each side held. Both the Rust SkyLight
    /// overlay (as `CGEventFlags`) and WindowServer's event stream (field 59) use it, so they cannot disagree.
    #[must_use]
    pub const fn event_flags(self) -> u32 {
        const SIDES: [(Modifiers, u32, u32); 8] = [
            (Modifiers::LEFT_SHIFT, FLAG_SHIFT, NX_DEVICELSHIFTKEYMASK),
            (Modifiers::RIGHT_SHIFT, FLAG_SHIFT, NX_DEVICERSHIFTKEYMASK),
            (Modifiers::LEFT_CONTROL, FLAG_CONTROL, NX_DEVICELCTLKEYMASK),
            (Modifiers::RIGHT_CONTROL, FLAG_CONTROL, NX_DEVICERCTLKEYMASK),
            (Modifiers::LEFT_OPTION, FLAG_ALTERNATE, NX_DEVICELALTKEYMASK),
            (
                Modifiers::RIGHT_OPTION,
                FLAG_ALTERNATE,
                NX_DEVICERALTKEYMASK,
            ),
            (Modifiers::LEFT_COMMAND, FLAG_COMMAND, NX_DEVICELCMDKEYMASK),
            (Modifiers::RIGHT_COMMAND, FLAG_COMMAND, NX_DEVICERCMDKEYMASK),
        ];
        let mut flags = 0;
        let mut index = 0;
        while index < SIDES.len() {
            let (bit, mask, side) = SIDES[index];
            if self.contains(bit) {
                flags |= mask | side;
            }
            index += 1;
        }
        if self.contains(Modifiers::CAPS_LOCK) {
            flags |= FLAG_ALPHA_SHIFT;
        }
        flags
    }
}

/// The Big Sur virtual keycode (`kVK_*`) of a modifier key, or `None` for any other key.
#[must_use]
pub const fn modifier_virtual_keycode(code: EvdevCode) -> Option<u16> {
    const KEY_LEFTCTRL: u32 = KeyCode::KEY_LEFTCTRL.code() as u32;
    const KEY_LEFTSHIFT: u32 = KeyCode::KEY_LEFTSHIFT.code() as u32;
    const KEY_RIGHTSHIFT: u32 = KeyCode::KEY_RIGHTSHIFT.code() as u32;
    const KEY_LEFTALT: u32 = KeyCode::KEY_LEFTALT.code() as u32;
    const KEY_CAPSLOCK: u32 = KeyCode::KEY_CAPSLOCK.code() as u32;
    const KEY_RIGHTCTRL: u32 = KeyCode::KEY_RIGHTCTRL.code() as u32;
    const KEY_RIGHTALT: u32 = KeyCode::KEY_RIGHTALT.code() as u32;
    const KEY_LEFTMETA: u32 = KeyCode::KEY_LEFTMETA.code() as u32;
    const KEY_RIGHTMETA: u32 = KeyCode::KEY_RIGHTMETA.code() as u32;
    Some(match code.0 {
        KEY_LEFTMETA => 55,
        KEY_RIGHTMETA => 54,
        KEY_LEFTSHIFT => 56,
        KEY_RIGHTSHIFT => 60,
        KEY_CAPSLOCK => 57,
        KEY_LEFTALT => 58,
        KEY_RIGHTALT => 61,
        KEY_LEFTCTRL => 59,
        KEY_RIGHTCTRL => 62,
        _ => return None,
    })
}

/// A modifier key by its index in IOKit's `NX_MODIFIERKEY_*` numbering, which is what
/// `SLSInputModifierKeyState` takes. Only index 4 (Command) is confirmed by a run on macOS Big Sur;
/// the others follow IOKit's `hidsystem/ev_keymap.h`. The left and right keys of a pair count as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoPrimitive, TryFromPrimitive)]
#[repr(i32)]
pub enum ModifierKey {
    /// `NX_MODIFIERKEY_ALPHALOCK`: Caps Lock is on.
    AlphaLock = 0,
    /// `NX_MODIFIERKEY_SHIFT`.
    Shift = 1,
    /// `NX_MODIFIERKEY_CONTROL`.
    Control = 2,
    /// `NX_MODIFIERKEY_ALTERNATE`, the Option key.
    Alternate = 3,
    /// `NX_MODIFIERKEY_COMMAND`.
    Command = 4,
}

impl ModifierKey {
    /// Whether the key is down (or, for Caps Lock, on) in `modifiers`.
    #[inline]
    pub const fn is_active(self, modifiers: Modifiers) -> bool {
        modifiers.intersects(match self {
            Self::AlphaLock => Modifiers::CAPS_LOCK,
            Self::Shift => Modifiers::LEFT_SHIFT.union(Modifiers::RIGHT_SHIFT),
            Self::Control => Modifiers::LEFT_CONTROL.union(Modifiers::RIGHT_CONTROL),
            Self::Alternate => Modifiers::LEFT_OPTION.union(Modifiers::RIGHT_OPTION),
            Self::Command => Modifiers::LEFT_COMMAND.union(Modifiers::RIGHT_COMMAND),
        })
    }
}

/// A Quartz mouse button. The variants follow evdev's `BTN_LEFT` through
/// `BTN_TASK`, which is Quartz's numbering too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, IntoPrimitive, TryFromPrimitive)]
#[repr(u32)]
pub enum MouseButton {
    /// `kCGMouseButtonLeft`.
    Left,
    /// `kCGMouseButtonRight`.
    Right,
    /// `kCGMouseButtonCenter`.
    Center,
    /// `BTN_SIDE`.
    Side,
    /// `BTN_EXTRA`.
    Extra,
    /// `BTN_FORWARD`.
    Forward,
    /// `BTN_BACK`.
    Back,
    /// `BTN_TASK`.
    Task,
}

impl MouseButton {
    /// The number of buttons.
    pub const COUNT: usize = 8;

    /// The button for an evdev code, or `None` for other codes.
    #[inline]
    pub fn from_evdev(code: EvdevCode) -> Option<Self> {
        Self::try_from(code.0.checked_sub(BTN_LEFT)?).ok()
    }

    /// The button's evdev code.
    #[inline]
    pub const fn evdev(self) -> EvdevCode {
        EvdevCode(BTN_LEFT + self as u32)
    }

    /// The button's bit in [`InputSnapshot::buttons`].
    #[inline]
    pub const fn mask(self) -> u32 {
        1 << self as u32
    }

    /// The button's position in per-button tables.
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// The pointer's button state at an input event or a pointer query.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputSnapshot {
    /// Host monotonic time of the last input, in nanoseconds.
    pub timestamp_ns: u64,
    /// Pressed buttons after this event, one [`MouseButton::mask`] bit each.
    pub buttons: u32,
    /// The number assigned to this button sequence on mouse-down.
    pub event_number: u32,
    /// How many clicks this sequence is part of.
    pub click_count: u32,
}

impl InputSnapshot {
    /// Whether `button` is held.
    #[inline]
    pub const fn is_pressed(self, button: MouseButton) -> bool {
        self.buttons & button.mask() != 0
    }

    /// The lowest numbered held button.
    #[inline]
    pub fn first_pressed(self) -> Option<MouseButton> {
        MouseButton::try_from(self.buttons.trailing_zeros()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_keys_follow_nx_indexes_and_pair_both_sides() {
        let key = |index| ModifierKey::try_from(index).ok();
        assert_eq!(key(4), Some(ModifierKey::Command));
        assert_eq!((key(5), key(8), key(-1)), (None, None, None));
        let held = Modifiers::RIGHT_SHIFT | Modifiers::LEFT_COMMAND | Modifiers::CAPS_LOCK;
        let active: Vec<_> = (0..5)
            .map(|index| ModifierKey::try_from(index).unwrap().is_active(held))
            .collect();
        assert_eq!(active, [true, true, false, false, true]);
        assert!(!ModifierKey::Shift.is_active(Modifiers::empty()));
    }

    #[test]
    fn evdev_codes_number_buttons_from_btn_left() {
        assert_eq!(
            MouseButton::from_evdev(EvdevCode(0x110)),
            Some(MouseButton::Left)
        );
        assert_eq!(
            MouseButton::from_evdev(EvdevCode(0x112)),
            Some(MouseButton::Center)
        );
        assert_eq!(
            MouseButton::from_evdev(EvdevCode(0x117)),
            Some(MouseButton::Task)
        );
        assert_eq!(MouseButton::from_evdev(EvdevCode(0x118)), None);
        assert_eq!(MouseButton::from_evdev(EvdevCode(0x10f)), None);
        assert_eq!(MouseButton::Right.evdev(), EvdevCode(0x111));
        assert_eq!(XkbKeycode(38).evdev(), Some(EvdevCode(30)));
        assert_eq!(XkbKeycode::from(EvdevCode(30)), XkbKeycode(38));
        assert_eq!(XkbKeycode(7).evdev(), None);
    }

    #[test]
    fn event_flags_carry_the_mask_and_the_side_of_each_held_modifier() {
        assert_eq!(Modifiers::empty().event_flags(), 0);
        assert_eq!(Modifiers::LEFT_SHIFT.event_flags(), 0x2_0002);
        assert_eq!(Modifiers::RIGHT_SHIFT.event_flags(), 0x2_0004);
        assert_eq!(
            (Modifiers::LEFT_SHIFT | Modifiers::RIGHT_SHIFT).event_flags(),
            0x2_0006
        );
        assert_eq!(Modifiers::RIGHT_CONTROL.event_flags(), 0x4_2000);
        assert_eq!(Modifiers::LEFT_OPTION.event_flags(), 0x8_0020);
        assert_eq!(Modifiers::RIGHT_COMMAND.event_flags(), 0x10_0010);
        assert_eq!(Modifiers::CAPS_LOCK.event_flags(), 0x1_0000);
        assert_eq!(
            (Modifiers::LEFT_COMMAND | Modifiers::LEFT_CONTROL).event_flags(),
            0x14_0009
        );
    }

    #[test]
    fn modifier_keys_have_virtual_keycodes_and_other_keys_none() {
        let code = |key| modifier_virtual_keycode(EvdevCode::from_key(key));
        assert_eq!(code(KeyCode::KEY_LEFTSHIFT), Some(56));
        assert_eq!(code(KeyCode::KEY_RIGHTMETA), Some(54));
        assert_eq!(code(KeyCode::KEY_CAPSLOCK), Some(57));
        assert_eq!(code(KeyCode::KEY_A), None);
        assert_eq!(modifier_virtual_keycode(EvdevCode(9999)), None);
    }

    #[test]
    fn snapshots_report_held_buttons() {
        let snapshot = InputSnapshot {
            buttons: MouseButton::Right.mask() | MouseButton::Center.mask(),
            ..InputSnapshot::default()
        };
        assert!(snapshot.is_pressed(MouseButton::Right));
        assert!(!snapshot.is_pressed(MouseButton::Left));
        assert_eq!(snapshot.first_pressed(), Some(MouseButton::Right));
        assert_eq!(InputSnapshot::default().first_pressed(), None);
    }
}
