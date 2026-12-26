//! The check of a hot key's modifiers.

use sugarplum_models::EventFlags;

use super::SetHotKey;
use crate::KeyEquivalent;

impl SetHotKey {
    /// Whether the modifiers are ones a hot key can have: any at all, or some of Shift, Control, Option, Command, the numeric
    /// pad and Fn (`and ecx, 0xbe0000` in `__XSetHotKey`).
    #[must_use]
    pub const fn has_valid_modifiers(&self) -> bool {
        const ALLOWED: EventFlags = EventFlags::SHIFT
            .union(EventFlags::CONTROL)
            .union(EventFlags::ALTERNATE)
            .union(EventFlags::COMMAND)
            .union(EventFlags::NUMERIC_PAD)
            .union(EventFlags::SECONDARY_FN);
        let modifiers = self.key.modifiers;
        modifiers.bits() == KeyEquivalent::ANY_MODIFIERS.bits() || ALLOWED.contains(modifiers)
    }
}
