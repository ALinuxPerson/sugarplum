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
