//! XKB-to-TIS layout selection and Big Sur dead-key translation.

use crate::keymap::KEYBOARD_TYPE;
use sugarplum_models::{KeyAction, VirtualKeycode};
use sugarplum_sys::Unavailable;
use sugarplum_sys::coregraphics::CGEventFlags;
use sugarplum_sys::hitoolbox::{InputSource, Layout, Translation};

/// The active keyboard layout and its pending dead key.
pub struct Keyboard {
    layout: Option<Layout>,
    dead_state: u32,
}

impl Keyboard {
    /// No layout.
    pub const fn new() -> Self {
        Self {
            layout: None,
            dead_state: 0,
        }
    }

    /// Switch layouts, forgetting any pending dead key.
    pub fn set_layout(&mut self, layout: Option<Layout>) {
        self.layout = layout;
        self.dead_state = 0;
    }

    /// Write the characters virtual key `key` types with `flags` into `buffer` and
    /// return their count. `None` without a layout or if translation fails.
    pub fn translate(
        &mut self,
        key: VirtualKeycode,
        flags: CGEventFlags,
        down: bool,
        buffer: &mut [u16],
    ) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let modifiers = carbon_modifiers(flags);
        // A key release must not consume the pending dead key.
        let mut scratch = 0;
        let dead_state = if down {
            &mut self.dead_state
        } else {
            &mut scratch
        };
        let request = Translation {
            code: key,
            action: if down { KeyAction::Down } else { KeyAction::Up },
            modifiers,
            keyboard_type: KEYBOARD_TYPE,
            no_dead_keys: !down,
        };
        layout.translate(request, dead_state, buffer).ok()?
    }

    /// The characters virtual key `key` gives in the current layout, as Big Sur puts them in the key
    /// event's fields: `(with only Shift applied, with every modifier in flags applied)`, each from
    /// [`character_code`]. Translated without dead keys, so a dead key gives its own character, and
    /// with a scratch dead state, so the pending dead key is neither used nor consumed. `None`
    /// without a layout or if translation fails.
    pub fn characters(&self, key: VirtualKeycode, flags: CGEventFlags) -> Option<(u16, u16)> {
        let layout = self.layout.as_ref()?;
        let character = |modifiers| {
            let mut scratch = 0;
            let mut buffer = [0; 8];
            let request = Translation {
                code: key,
                action: KeyAction::Down,
                modifiers,
                keyboard_type: KEYBOARD_TYPE,
                no_dead_keys: true,
            };
            let length = layout
                .translate(request, &mut scratch, &mut buffer)
                .ok()??;
            Some(character_code(&buffer[..length]))
        };
        Some((
            character(shift_only_modifiers(flags))?,
            character(carbon_modifiers(flags))?,
        ))
    }
}

/// The Carbon modifier state `UCKeyTranslate` takes (`EventModifiers >> 8`) for event flags.
fn carbon_modifiers(flags: CGEventFlags) -> u32 {
    [
        (CGEventFlags::MaskCommand, 1),
        (CGEventFlags::MaskShift, 2),
        (CGEventFlags::MaskAlphaShift, 4),
        (CGEventFlags::MaskAlternate, 8),
        (CGEventFlags::MaskControl, 16),
    ]
    .into_iter()
    .filter(|(flag, _)| flags.contains(*flag))
    .map(|(_, mask)| mask)
    .sum()
}

/// The Carbon modifier state with only Shift kept. Caps Lock is left out: Big Sur's field 78 was
/// not observed with it.
pub fn shift_only_modifiers(flags: CGEventFlags) -> u32 {
    carbon_modifiers(flags & CGEventFlags::MaskShift)
}

/// What a key event's character fields hold for translated text: the code point if it is one
/// UTF-16 unit below 256, else 0. Big Sur was only observed with such characters.
pub const fn character_code(text: &[u16]) -> u16 {
    match text {
        &[unit] if unit < 256 => unit,
        _ => 0,
    }
}

impl Default for Keyboard {
    fn default() -> Self {
        Self::new()
    }
}

/// TIS selection runs on the AppKit main thread. The layout data is copied so
/// the IPC reader can translate without holding a TIS object.
pub fn select_layout(xkb: &str) -> Option<Layout> {
    fn layout_name(xkb: &str) -> Option<&'static str> {
        Some(match xkb {
            "us" => "US",
            "us:dvorak" => "Dvorak",
            "us:colemak" => "Colemak",
            "us:intl" => "USInternational-PC",
            "gb" => "British",
            "de" | "de:nodeadkeys" => "German",
            "fr" => "French",
            "es" => "Spanish-ISO",
            "it" => "Italian-Pro",
            "pt" => "Portuguese",
            "br" => "Brazilian-ABNT2",
            "ch" => "SwissGerman",
            "ch:fr" => "SwissFrench",
            "be" => "Belgian",
            "nl" => "Dutch",
            "se" => "Swedish-Pro",
            "no" => "Norwegian",
            "dk" => "Danish",
            "fi" => "Finnish",
            "pl" => "PolishPro",
            "cz" => "Czech",
            "hu" => "Hungarian",
            "ru" => "Russian",
            _ => return None,
        })
    }

    fn switch_to(xkb: &str, wanted: Option<&str>) -> Result<Option<Layout>, Unavailable> {
        let found = match wanted {
            Some(id) => InputSource::with_id(id)?,
            None => None,
        };
        if let Some(found) = &found {
            let enabled = found.enable().unwrap_or(-1);
            let selected = found.select().unwrap_or(-1);
            tracing::debug!(xkb, enabled, selected, "requested keyboard layout");
        }
        let current = InputSource::current()?;
        let active = match &current {
            Some(source) => source.id()?,
            None => None,
        };
        // If selecting did not take, read the wanted source's data directly.
        let alternate = match &found {
            Some(found) if wanted != active.as_deref() => found.layout()?,
            _ => None,
        };
        let layout = match (alternate, &current) {
            (Some(layout), _) => Some(layout),
            (None, Some(source)) => source.layout()?,
            (None, None) => None,
        };
        tracing::info!(xkb, ?wanted, current = ?active, uchr = ?layout.as_ref().map(Layout::len), "keyboard layout");
        Ok(layout)
    }

    let wanted = layout_name(xkb).map(|id| format!("com.apple.keylayout.{id}"));
    match switch_to(xkb, wanted.as_deref()) {
        Ok(layout) => layout,
        Err(error) => {
            tracing::warn!(xkb, %error, "TIS unavailable; using US key fallback");
            None
        }
    }
}
