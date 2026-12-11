//! XKB-to-TIS layout selection and Big Sur dead-key translation.

use crate::keymap::{CAPS, COMMAND, CONTROL, OPTION, SHIFT};
use a4d_sys::{cf, darwin};
use darwin::Raw;
use std::ffi::CString;
use std::ptr::null_mut;

pub struct Keyboard {
    layout: Option<Vec<u32>>,
    dead_state: u32,
}

impl Keyboard {
    pub const fn new() -> Self {
        Self {
            layout: None,
            dead_state: 0,
        }
    }

    pub fn set_layout(&mut self, layout: Option<Vec<u32>>) {
        self.layout = layout;
        self.dead_state = 0;
    }

    #[allow(unsafe_code)]
    pub fn translate(
        &mut self,
        key: u16,
        flags: u64,
        down: bool,
        buffer: &mut [u16],
    ) -> Option<usize> {
        type Translate = unsafe extern "C" fn(
            *const u32,
            u16,
            u16,
            u32,
            u32,
            u32,
            *mut u32,
            usize,
            *mut usize,
            *mut u16,
        ) -> i32;
        let layout = self.layout.as_ref()?;
        let translate = unsafe { a4d_sys::darwin_fn!(c"UCKeyTranslate", Translate) }?;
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
        let mut scratch = 0;
        let mut length = 0;
        let status = unsafe {
            translate(
                layout.as_ptr(),
                key,
                u16::from(!down),
                modifiers,
                40,
                u32::from(!down),
                if down {
                    &mut self.dead_state
                } else {
                    &mut scratch
                },
                buffer.len(),
                &mut length,
                buffer.as_mut_ptr(),
            )
        };
        (status == 0 && length <= buffer.len()).then_some(length)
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

/// TIS selection runs on the AppKit main thread. The result is copied into an
/// aligned buffer so the IPC reader can translate without holding a TIS object.
#[allow(unsafe_code)]
pub fn select_layout(xkb: &str) -> Option<Vec<u32>> {
    type List = unsafe extern "C" fn(Raw, u8) -> Raw;
    type Status = unsafe extern "C" fn(Raw) -> i32;
    type Copy = unsafe extern "C" fn() -> Raw;
    type Property = unsafe extern "C" fn(Raw, Raw) -> Raw;
    let load = || unsafe {
        let create = a4d_sys::darwin_fn!(c"TISCreateInputSourceList", List)?;
        let current = a4d_sys::darwin_fn!(c"TISCopyCurrentKeyboardLayoutInputSource", Copy)?;
        let property = a4d_sys::darwin_fn!(c"TISGetInputSourceProperty", Property)?;
        let id_key = *darwin::symbol(c"kTISPropertyInputSourceID")?
            .cast::<Raw>()
            .as_ptr();
        let data_key = *darwin::symbol(c"kTISPropertyUnicodeKeyLayoutData")?
            .cast::<Raw>()
            .as_ptr();
        (!id_key.is_null() && !data_key.is_null())
            .then_some((create, current, property, id_key, data_key))
    };
    let Some((create, current, property, id_key, data_key)) = load() else {
        tracing::warn!(xkb, "TIS unavailable; using US key fallback");
        return None;
    };
    let wanted = layout_name(xkb).map(|id| format!("com.apple.keylayout.{id}"));
    let list = wanted.as_deref().and_then(|name| {
        let name = cf::string(&CString::new(name).ok()?)?;
        let properties = cf::dictionary()?;
        unsafe {
            cf::insert(&properties, id_key, name.as_raw());
            cf::Object::from_owned(create(properties.as_raw(), 1))
        }
    });
    let found = list
        .as_ref()
        .map_or(null_mut(), |list| unsafe { cf::first(list) });
    if !found.is_null() {
        let enable = unsafe { a4d_sys::darwin_fn!(c"TISEnableInputSource", Status) };
        let select = unsafe { a4d_sys::darwin_fn!(c"TISSelectInputSource", Status) };
        let enabled = enable.map_or(-1, |enable| unsafe { enable(found) });
        let selected = select.map_or(-1, |select| unsafe { select(found) });
        tracing::debug!(xkb, enabled, selected, "requested keyboard layout");
    }
    let current = unsafe { cf::Object::from_owned(current()) };
    let current_source = current.as_ref().map_or(null_mut(), cf::Object::as_raw);
    let read_property = |source: Raw, key| {
        if source.is_null() {
            null_mut()
        } else {
            unsafe { property(source, key) }
        }
    };
    let active = unsafe { cf::read_string(read_property(current_source, id_key)) };
    let active_data = read_property(current_source, data_key);
    let alternate = if wanted != active {
        read_property(found, data_key)
    } else {
        null_mut()
    };
    let data = if alternate.is_null() {
        active_data
    } else {
        alternate
    };
    let bytes = unsafe { cf::copy_data(data) };
    tracing::info!(xkb, wanted = ?wanted, current = ?active, uchr = ?bytes.as_ref().map(Vec::len), "keyboard layout");
    bytes.map(|bytes| {
        bytes
            .chunks(4)
            .map(|chunk| {
                let mut word = [0; 4];
                word[..chunk.len()].copy_from_slice(chunk);
                u32::from_ne_bytes(word)
            })
            .collect()
    })
}
