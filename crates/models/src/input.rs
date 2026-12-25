//! Keyboard and pointer state shared by WindowServer and SkyLight.

use evdev::KeyCode;
use num_enum::{IntoPrimitive, TryFromPrimitive};

use crate::id::newtype;
use crate::time::HostTime;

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

newtype! {
    /// A Mac virtual key code (`kVK_*`), which names a key by its place on the keyboard.
    VirtualKeycode(u16)
}

newtype! {
    /// A kind of keyboard, as `LMGetKbdType` numbers it. Keyboard layouts can have other tables for each.
    KeyboardType(u32)
}

newtype! {
    /// One taking of the key focus: what `StealKeyFocusReturningID` answers and `ReleaseKeyFocusWithID` gives back.
    KeyFocusId(u32)
}

bitflags::bitflags! {
    /// How a client takes the key focus. The meanings are read from Big Sur's server, and the names are ours. The recorded values
    /// (`0x80`, `0x880` and `0xc80`) have no other bits. Decode them with [`from_bits_retain`](Self::from_bits_retain) all the same,
    /// which keeps any that a client sets.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct KeyFocusOptions: u32 {
        /// Get the keys back when a connection that takes them later releases them. Without it, that ends this taking.
        const RESUMES = 0x80;
        /// Take the keys but not the typing focus, which stays with the app that had it.
        const NOT_TYPING = 0x400;
        /// Keep the keys when another app comes to the front or a window of another app is pressed.
        const PERSISTS = 0x800;
    }
}

/// What a key does, in `UCKeyTranslate`'s numbering (`kUCKeyAction*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoPrimitive)]
#[repr(u16)]
pub enum KeyAction {
    /// It goes down.
    Down = 0,
    /// It goes up.
    Up = 1,
    /// It is held and repeats.
    AutoRepeat = 2,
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

bitflags::bitflags! {
    /// A set of mouse buttons, one bit per [`MouseButton`] number ([`MouseButton::mask`]).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct MouseButtons: u32 {
        /// [`MouseButton::Left`].
        const LEFT = 1;
        /// [`MouseButton::Right`].
        const RIGHT = 1 << 1;
        /// [`MouseButton::Center`].
        const CENTER = 1 << 2;
        /// [`MouseButton::Side`].
        const SIDE = 1 << 3;
        /// [`MouseButton::Extra`].
        const EXTRA = 1 << 4;
        /// [`MouseButton::Forward`].
        const FORWARD = 1 << 5;
        /// [`MouseButton::Back`].
        const BACK = 1 << 6;
        /// [`MouseButton::Task`].
        const TASK = 1 << 7;
    }
}

bitflags::bitflags! {
    /// A set of event types: bit n is [`EventType`] n ([`EventType::mask`]). Only the types this project acts on are
    /// named. Apple's clients set others (`0xee5cffde` is recorded), so decode a mask with
    /// [`from_bits_retain`](Self::from_bits_retain), which keeps them.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct EventMask: u32 {
        /// The left button went down.
        const LEFT_MOUSE_DOWN = 1 << 1;
        /// The left button went up.
        const LEFT_MOUSE_UP = 1 << 2;
        /// The right button went down.
        const RIGHT_MOUSE_DOWN = 1 << 3;
        /// The right button went up.
        const RIGHT_MOUSE_UP = 1 << 4;
        /// The pointer moved with no button held.
        const MOUSE_MOVED = 1 << 5;
        /// The pointer moved with the left button held.
        const LEFT_MOUSE_DRAGGED = 1 << 6;
        /// The pointer moved with the right button held.
        const RIGHT_MOUSE_DRAGGED = 1 << 7;
        /// The pointer entered a region.
        const MOUSE_ENTERED = 1 << 8;
        /// The pointer left a region.
        const MOUSE_EXITED = 1 << 9;
        /// Another button went down.
        const OTHER_MOUSE_DOWN = 1 << 25;
        /// Another button went up.
        const OTHER_MOUSE_UP = 1 << 26;
        /// The pointer moved with another button held.
        const OTHER_MOUSE_DRAGGED = 1 << 27;
    }
}

newtype! {
    /// The type of an event (`CGEventType`). Only the types this project acts on are named. Apple's WindowServer sends
    /// others, which are carried as sent.
    EventType(u32)
}

impl EventType {
    /// The left button went down.
    pub const LEFT_MOUSE_DOWN: Self = Self(1);
    /// The left button went up.
    pub const LEFT_MOUSE_UP: Self = Self(2);
    /// The right button went down.
    pub const RIGHT_MOUSE_DOWN: Self = Self(3);
    /// The right button went up.
    pub const RIGHT_MOUSE_UP: Self = Self(4);
    /// The pointer moved with no button held.
    pub const MOUSE_MOVED: Self = Self(5);
    /// The pointer moved with the left button held.
    pub const LEFT_MOUSE_DRAGGED: Self = Self(6);
    /// The pointer moved with the right button held.
    pub const RIGHT_MOUSE_DRAGGED: Self = Self(7);
    /// The pointer entered a region.
    pub const MOUSE_ENTERED: Self = Self(8);
    /// The pointer left a region.
    pub const MOUSE_EXITED: Self = Self(9);
    /// A key that is not a modifier went down.
    pub const KEY_DOWN: Self = Self(10);
    /// A key that is not a modifier went up.
    pub const KEY_UP: Self = Self(11);
    /// A modifier key changed.
    pub const FLAGS_CHANGED: Self = Self(12);
    /// An event AppKit defines (`NSEventTypeAppKitDefined`), whose subtype says which.
    pub const KIT_DEFINED: Self = Self(13);
    /// A process was deactivated: 12 samples, always at (0, 0), flags 64, with the
    /// process fields 64 to 75.
    pub const PROCESS_DEACTIVATED: Self = Self(19);
    /// Something happened to a process or its key focus: which is in the process fields 64 to 75.
    pub const PROCESS_NOTIFICATION: Self = Self(21);
    /// Another button went down.
    pub const OTHER_MOUSE_DOWN: Self = Self(25);
    /// Another button went up.
    pub const OTHER_MOUSE_UP: Self = Self(26);
    /// The pointer moved with another button held.
    pub const OTHER_MOUSE_DRAGGED: Self = Self(27);

    /// The type of a press (`down`) or release of `button`.
    #[inline]
    #[must_use]
    pub const fn button(button: MouseButton, down: bool) -> Self {
        match (button, down) {
            (MouseButton::Left, true) => Self::LEFT_MOUSE_DOWN,
            (MouseButton::Left, false) => Self::LEFT_MOUSE_UP,
            (MouseButton::Right, true) => Self::RIGHT_MOUSE_DOWN,
            (MouseButton::Right, false) => Self::RIGHT_MOUSE_UP,
            (_, true) => Self::OTHER_MOUSE_DOWN,
            (_, false) => Self::OTHER_MOUSE_UP,
        }
    }

    /// The type of a pointer move: a drag by the button that is `held`, if one is.
    #[inline]
    #[must_use]
    pub const fn motion(held: Option<MouseButton>) -> Self {
        match held {
            None => Self::MOUSE_MOVED,
            Some(MouseButton::Left) => Self::LEFT_MOUSE_DRAGGED,
            Some(MouseButton::Right) => Self::RIGHT_MOUSE_DRAGGED,
            Some(_) => Self::OTHER_MOUSE_DRAGGED,
        }
    }

    /// Whether the pointer moved, with a button held or not.
    #[inline]
    #[must_use]
    pub const fn is_pointer_motion(self) -> bool {
        matches!(
            self,
            Self::MOUSE_MOVED
                | Self::LEFT_MOUSE_DRAGGED
                | Self::RIGHT_MOUSE_DRAGGED
                | Self::OTHER_MOUSE_DRAGGED
        )
    }

    /// The set of this type alone, empty for a type over 31, which a mask has no bit for.
    #[inline]
    #[must_use]
    pub const fn mask(self) -> EventMask {
        match 1u32.checked_shl(self.0) {
            Some(bit) => EventMask::from_bits_retain(bit),
            None => EventMask::empty(),
        }
    }
}

/// `LMGetKbdType` for the ANSI keyboard the evdev tables describe. A real Mac ANSI keyboard reports 40; the
/// reference VM's posted events carried 46, the default event source's.
pub const KEYBOARD_TYPE: KeyboardType = KeyboardType(40);

bitflags::bitflags! {
    /// The device-independent bits of an event's flags word, from Quartz's `CGEventFlags`. The word also has bits that
    /// say which side's modifier key is held ([`Modifiers::event_flags`]), so decode one with
    /// [`from_bits_retain`](Self::from_bits_retain), which keeps them.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct EventFlags: u32 {
        /// `kCGEventFlagMaskAlphaShift`: Caps Lock is on.
        const ALPHA_SHIFT = 0x1_0000;
        /// `kCGEventFlagMaskShift`.
        const SHIFT = 0x2_0000;
        /// `kCGEventFlagMaskControl`.
        const CONTROL = 0x4_0000;
        /// `kCGEventFlagMaskAlternate`, the Option key.
        const ALTERNATE = 0x8_0000;
        /// `kCGEventFlagMaskCommand`.
        const COMMAND = 0x10_0000;
        /// `kCGEventFlagMaskNumericPad`: the key is on the numeric pad or is an arrow key.
        const NUMERIC_PAD = 0x20_0000;
        /// `kCGEventFlagMaskSecondaryFn`: the Fn key, or a key that has the flag by itself (function and navigation keys).
        const SECONDARY_FN = 0x80_0000;
    }
}

// The bits that name a side, from IOKit's `hidsystem/IOLLEvent.h`.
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
    pub const fn event_flags(self) -> EventFlags {
        const SIDES: [(Modifiers, EventFlags, u32); 8] = [
            (
                Modifiers::LEFT_SHIFT,
                EventFlags::SHIFT,
                NX_DEVICELSHIFTKEYMASK,
            ),
            (
                Modifiers::RIGHT_SHIFT,
                EventFlags::SHIFT,
                NX_DEVICERSHIFTKEYMASK,
            ),
            (
                Modifiers::LEFT_CONTROL,
                EventFlags::CONTROL,
                NX_DEVICELCTLKEYMASK,
            ),
            (
                Modifiers::RIGHT_CONTROL,
                EventFlags::CONTROL,
                NX_DEVICERCTLKEYMASK,
            ),
            (
                Modifiers::LEFT_OPTION,
                EventFlags::ALTERNATE,
                NX_DEVICELALTKEYMASK,
            ),
            (
                Modifiers::RIGHT_OPTION,
                EventFlags::ALTERNATE,
                NX_DEVICERALTKEYMASK,
            ),
            (
                Modifiers::LEFT_COMMAND,
                EventFlags::COMMAND,
                NX_DEVICELCMDKEYMASK,
            ),
            (
                Modifiers::RIGHT_COMMAND,
                EventFlags::COMMAND,
                NX_DEVICERCMDKEYMASK,
            ),
        ];
        let mut flags = 0;
        let mut index = 0;
        while index < SIDES.len() {
            let (bit, mask, side) = SIDES[index];
            if self.contains(bit) {
                flags |= mask.bits() | side;
            }
            index += 1;
        }
        if self.contains(Modifiers::CAPS_LOCK) {
            flags |= EventFlags::ALPHA_SHIFT.bits();
        }
        EventFlags::from_bits_retain(flags)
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

    /// The set of this button alone.
    #[inline]
    pub const fn mask(self) -> MouseButtons {
        MouseButtons::from_bits_retain(1 << self as u32)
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
    /// When the last input happened.
    pub timestamp: HostTime,
    /// Pressed buttons after this event.
    pub buttons: MouseButtons,
    /// The number assigned to this button sequence on mouse-down.
    pub event_number: u32,
    /// How many clicks this sequence is part of.
    pub click_count: u32,
}

impl InputSnapshot {
    /// Whether `button` is held.
    #[inline]
    pub const fn is_pressed(self, button: MouseButton) -> bool {
        self.buttons.contains(button.mask())
    }

    /// The lowest numbered held button.
    #[inline]
    pub fn first_pressed(self) -> Option<MouseButton> {
        MouseButton::try_from(self.buttons.bits().trailing_zeros()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(Modifiers::empty().event_flags().bits(), 0);
        assert_eq!(Modifiers::LEFT_SHIFT.event_flags().bits(), 0x2_0002);
        assert_eq!(Modifiers::RIGHT_SHIFT.event_flags().bits(), 0x2_0004);
        assert_eq!(
            (Modifiers::LEFT_SHIFT | Modifiers::RIGHT_SHIFT)
                .event_flags()
                .bits(),
            0x2_0006
        );
        assert_eq!(Modifiers::RIGHT_CONTROL.event_flags().bits(), 0x4_2000);
        assert_eq!(Modifiers::LEFT_OPTION.event_flags().bits(), 0x8_0020);
        assert_eq!(Modifiers::RIGHT_COMMAND.event_flags().bits(), 0x10_0010);
        assert_eq!(Modifiers::CAPS_LOCK.event_flags().bits(), 0x1_0000);
        assert_eq!(
            (Modifiers::LEFT_COMMAND | Modifiers::LEFT_CONTROL)
                .event_flags()
                .bits(),
            0x14_0009
        );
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
        // A bit past the last button is no button, and does not hide one below it.
        let unnamed = |bits| InputSnapshot {
            buttons: MouseButtons::from_bits_retain(bits),
            ..InputSnapshot::default()
        };
        assert_eq!(unnamed(1 << 8).first_pressed(), None);
        assert_eq!(
            unnamed(1 << 8 | 1 << 7).first_pressed(),
            Some(MouseButton::Task)
        );
    }

    #[test]
    fn each_event_type_has_its_named_flag() {
        use bitflags::Flags as _;

        let named = [
            (EventType::LEFT_MOUSE_DOWN, EventMask::LEFT_MOUSE_DOWN),
            (EventType::LEFT_MOUSE_UP, EventMask::LEFT_MOUSE_UP),
            (EventType::RIGHT_MOUSE_DOWN, EventMask::RIGHT_MOUSE_DOWN),
            (EventType::RIGHT_MOUSE_UP, EventMask::RIGHT_MOUSE_UP),
            (EventType::MOUSE_MOVED, EventMask::MOUSE_MOVED),
            (EventType::LEFT_MOUSE_DRAGGED, EventMask::LEFT_MOUSE_DRAGGED),
            (
                EventType::RIGHT_MOUSE_DRAGGED,
                EventMask::RIGHT_MOUSE_DRAGGED,
            ),
            (EventType::MOUSE_ENTERED, EventMask::MOUSE_ENTERED),
            (EventType::MOUSE_EXITED, EventMask::MOUSE_EXITED),
            (EventType::OTHER_MOUSE_DOWN, EventMask::OTHER_MOUSE_DOWN),
            (EventType::OTHER_MOUSE_UP, EventMask::OTHER_MOUSE_UP),
            (
                EventType::OTHER_MOUSE_DRAGGED,
                EventMask::OTHER_MOUSE_DRAGGED,
            ),
        ];
        for (kind, flag) in named {
            assert_eq!(kind.mask(), flag, "{kind}");
        }
        assert_eq!(named.len(), EventMask::FLAGS.len(), "every flag is listed");
        // A type without a flag keeps its bit, and one past the mask has none.
        assert_eq!(EventType::KEY_DOWN.mask().bits(), 0x400);
        assert_eq!(EventType(31).mask().bits(), 0x8000_0000);
        assert_eq!(EventType(32).mask(), EventMask::empty());
        assert_eq!(EventType(u32::MAX).mask(), EventMask::empty());
    }

    #[test]
    fn the_type_of_a_pointer_event_follows_its_button() {
        for (button, down, up, dragged) in [
            (MouseButton::Left, 1, 2, 6),
            (MouseButton::Right, 3, 4, 7),
            (MouseButton::Center, 25, 26, 27),
            (MouseButton::Task, 25, 26, 27),
        ] {
            assert_eq!(EventType::button(button, true), EventType(down));
            assert_eq!(EventType::button(button, false), EventType(up));
            assert_eq!(EventType::motion(Some(button)), EventType(dragged));
        }
        assert_eq!(EventType::motion(None), EventType(5));
        let motions: Vec<u32> = (0..64)
            .filter(|&kind| EventType(kind).is_pointer_motion())
            .collect();
        assert_eq!(motions, [5, 6, 7, 27]);
    }

    #[test]
    fn each_button_has_its_named_flag() {
        for (button, flag) in [
            (MouseButton::Left, MouseButtons::LEFT),
            (MouseButton::Right, MouseButtons::RIGHT),
            (MouseButton::Center, MouseButtons::CENTER),
            (MouseButton::Side, MouseButtons::SIDE),
            (MouseButton::Extra, MouseButtons::EXTRA),
            (MouseButton::Forward, MouseButtons::FORWARD),
            (MouseButton::Back, MouseButtons::BACK),
            (MouseButton::Task, MouseButtons::TASK),
        ] {
            assert_eq!(button.mask(), flag, "{button:?}");
        }
    }
}
