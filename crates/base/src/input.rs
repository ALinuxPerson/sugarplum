//! Keyboard and pointer event metadata shared by WindowServer and SkyLight.

use crate::AquaIpcMsg;

/// Buttons BTN_LEFT through BTN_TASK, in Quartz order starting with left, right and center.
pub const MOUSE_BUTTON_COUNT: usize = 8;

pub fn mouse_button(evdev: u32) -> Option<u32> {
    let button = evdev.checked_sub(0x110)?;
    (button < MOUSE_BUTTON_COUNT as u32).then_some(button)
}

/// Little-endian values in the text field of input events and pointer query replies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputSnapshot {
    pub timestamp_ns: u64,
    /// Pressed buttons after this event, indexed by Quartz mouse button number.
    pub buttons: u32,
    /// The number assigned to this button sequence on mouse-down.
    pub event_number: u32,
    pub click_count: u32,
}

impl InputSnapshot {
    pub fn is_pressed(self, button: u32) -> bool {
        button < MOUSE_BUTTON_COUNT as u32 && self.buttons & (1 << button) != 0
    }

    pub(crate) fn write(self, msg: &mut AquaIpcMsg) {
        msg.text[..8].copy_from_slice(&self.timestamp_ns.to_le_bytes());
        msg.text[8..12].copy_from_slice(&self.buttons.to_le_bytes());
        msg.text[12..16].copy_from_slice(&self.event_number.to_le_bytes());
        msg.text[16..20].copy_from_slice(&self.click_count.to_le_bytes());
    }

    pub(crate) fn read(msg: &AquaIpcMsg) -> Self {
        Self {
            timestamp_ns: u64::from_le_bytes(msg.text[..8].try_into().unwrap()),
            buttons: u32::from_le_bytes(msg.text[8..12].try_into().unwrap()),
            event_number: u32::from_le_bytes(msg.text[12..16].try_into().unwrap()),
            click_count: u32::from_le_bytes(msg.text[16..20].try_into().unwrap()),
        }
    }
}
