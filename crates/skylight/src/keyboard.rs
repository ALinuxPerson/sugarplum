//! XKB-to-TIS layout selection and Big Sur dead-key translation.

use crate::keymap::{CAPS, COMMAND, CONTROL, OPTION, SHIFT};
use a4d_sys::Unavailable;
use a4d_sys::hitoolbox::{InputSource, Layout};

pub struct Keyboard {
    layout: Option<Layout>,
    dead_state: u32,
}

impl Keyboard {
    pub const fn new() -> Self {
        Self {
            layout: None,
            dead_state: 0,
        }
    }

    pub fn set_layout(&mut self, layout: Option<Layout>) {
        self.layout = layout;
        self.dead_state = 0;
    }

    pub fn translate(
        &mut self,
        key: u16,
        flags: u64,
        down: bool,
        buffer: &mut [u16],
    ) -> Option<usize> {
        // `LMGetKbdType` for the ANSI keyboard the evdev table describes.
        const KEYBOARD_TYPE: u32 = 40;
        let layout = self.layout.as_ref()?;
        let modifiers = [
            (COMMAND, 1),
            (SHIFT, 2),
            (CAPS, 4),
            (OPTION, 8),
            (CONTROL, 16),
        ]
        .into_iter()
        .filter(|(flag, _)| flags & flag != 0)
        .map(|(_, mask)| mask)
        .sum();
        // A key release must not consume the pending dead key.
        let mut scratch = 0;
        let dead_state = if down {
            &mut self.dead_state
        } else {
            &mut scratch
        };
        layout
            .translate(key, down, modifiers, KEYBOARD_TYPE, dead_state, buffer)
            .ok()?
    }
}

impl Default for Keyboard {
    fn default() -> Self {
        Self::new()
    }
}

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

/// TIS selection runs on the AppKit main thread. The layout data is copied so
/// the IPC reader can translate without holding a TIS object.
pub fn select_layout(xkb: &str) -> Option<Layout> {
    let wanted = layout_name(xkb).map(|id| format!("com.apple.keylayout.{id}"));
    match switch_to(xkb, wanted.as_deref()) {
        Ok(layout) => layout,
        Err(error) => {
            tracing::warn!(xkb, %error, "TIS unavailable; using US key fallback");
            None
        }
    }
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
