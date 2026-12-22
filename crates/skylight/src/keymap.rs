//! The shared keyboard table and modifiers as Core Graphics flags.

use sugarplum_models::{EventFlags, KeyboardType, Modifiers};
use sugarplum_sys::coregraphics::CGEventFlags;

/// `LMGetKbdType` for the ANSI keyboard the shared table ([`sugarplum_models::keymap`]) describes.
pub const KEYBOARD_TYPE: KeyboardType = sugarplum_models::KEYBOARD_TYPE;

/// The shared flags as Core Graphics', which have the same bits.
pub fn event_flags(flags: EventFlags) -> CGEventFlags {
    CGEventFlags::from_bits_retain(flags.bits().into())
}

/// Map a WindowServer snapshot to Core Graphics flags: the shared modifier mapping
/// ([`Modifiers::event_flags`], also what WindowServer's event stream carries) and the non-coalesced bit.
pub fn modifier_flags(snapshot: Modifiers) -> CGEventFlags {
    CGEventFlags::MaskNonCoalesced | event_flags(snapshot.event_flags())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_flags_keep_the_mapping_the_overlay_always_had() {
        assert_eq!(modifier_flags(Modifiers::empty()).bits(), 0x100);
        assert_eq!(modifier_flags(Modifiers::LEFT_SHIFT).bits(), 0x20102);
        assert_eq!(
            modifier_flags(Modifiers::LEFT_SHIFT | Modifiers::RIGHT_SHIFT).bits(),
            0x20106
        );
        assert_eq!(modifier_flags(Modifiers::CAPS_LOCK).bits(), 0x10100);
        assert_eq!(
            modifier_flags(Modifiers::RIGHT_COMMAND | Modifiers::RIGHT_CONTROL).bits(),
            0x142110
        );
    }

    #[test]
    fn the_shared_flags_are_core_graphics_flags() {
        for (shared, own) in [
            (EventFlags::ALPHA_SHIFT, CGEventFlags::MaskAlphaShift),
            (EventFlags::SHIFT, CGEventFlags::MaskShift),
            (EventFlags::CONTROL, CGEventFlags::MaskControl),
            (EventFlags::ALTERNATE, CGEventFlags::MaskAlternate),
            (EventFlags::COMMAND, CGEventFlags::MaskCommand),
            (EventFlags::NUMERIC_PAD, CGEventFlags::MaskNumericPad),
            (EventFlags::SECONDARY_FN, CGEventFlags::MaskSecondaryFn),
        ] {
            assert_eq!(event_flags(shared), own);
        }
    }
}
