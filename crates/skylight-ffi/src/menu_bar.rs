//! The menu bar C ABI. An app describes its bar to WindowServer, which draws it: see
//! `docs/internals/events-and-menus.md`.
//!
//! Each signature was read from the Big Sur 20G1443 x86_64 disassembly (`SkyLight`).

use color::Rgba8;
use sugarplum_models::{ConnectionId, DesktopLength, MenuBarRecord, MenuBarRect, WindowId};
use sugarplum_sys::{cf, darwin::Raw};

use super::{logging::with_logging, skylight, spaces::display_identifier};

/// What `SLSSetMenuBars` returns for a NULL array of bars (`kCGErrorIllegalArgument` is 1001).
const NO_BARS: i32 = 0x3e9;

/// The menu bar's keys, as Big Sur's HIToolbox and Darling's both send them.
const IMAGE_WINDOW: &str = "menuBarImageWindow";
const INACTIVE_IMAGE_WINDOW: &str = "menuBarInactiveImageWindow";
const AVAILABLE_SPACE: &str = "menuBarStatusBarAvailableSpace";
const FLAGS: &str = "menuBarFlags";
const REVEALED: &str = "kSLMenuBarIsRevealedKey";
const TITLES: &str = "menuBarMenuTitlesArray";
const TINT: &str = "menuBarTitleMaterialTintColor";
const REDUCE_TRANSPARENCY: &str = "kSLSMenuBarReduceTransparency";
const INCREASED_CONTRAST: &str = "kSLSMenuBarIncreasedContrast";
const RTL: &str = "menuBarRTL";

// The CF arguments below are checked for null and type by the `cf` readers. The caller of each
// exported function guarantees that a non-null argument is a live CF object.

/// The value stored under `key`, borrowed, or null.
#[allow(unsafe_code)]
fn value(dictionary: Raw, key: &str) -> Raw {
    // SAFETY: `dictionary` is null or live, and the readers check its type.
    unsafe { cf::dictionary_value(dictionary, key) }
}

/// A CFNumber, or a CFBoolean, as an integer.
#[allow(unsafe_code)]
fn integer(object: Raw) -> Option<i64> {
    // SAFETY: `object` is null or live, and the reader checks its type.
    let number = unsafe { cf::read_i64(object) };
    // SAFETY: as above.
    number.or_else(|| unsafe { cf::read_bool(object) }.map(i64::from))
}

/// A window number, if the value is a number that is one.
#[allow(unsafe_code)]
fn window(object: Raw) -> WindowId {
    // SAFETY: `object` is null or live, and the reader checks its type.
    let number = unsafe { cf::read_i64(object) };
    number
        .and_then(|number| u32::try_from(number).ok())
        .map_or(WindowId::NONE, WindowId)
}

/// A flag from the attributes: a CFBoolean or a CFNumber.
fn flag(object: Raw) -> bool {
    integer(object).is_some_and(|number| number != 0)
}

#[allow(unsafe_code)]
fn available_space(object: Raw) -> Option<DesktopLength> {
    // SAFETY: `object` is null or live, and the reader checks its type.
    let number = unsafe { cf::read_i64(object) };
    number
        .and_then(|space| i32::try_from(space).ok())
        .map(DesktopLength::new)
}

#[allow(unsafe_code)]
fn flags(object: Raw) -> u32 {
    // SAFETY: `object` is null or live, and the reader checks its type.
    let number = unsafe { cf::read_i64(object) };
    number.map_or(0, |flags| flags as u32)
}

#[allow(unsafe_code)]
fn color(object: Raw) -> Option<Rgba8> {
    // SAFETY: `object` is null or live, and the reader checks its type.
    let color = unsafe { cf::read_color(object) };
    color.map(|color| color.to_rgba8())
}

/// The first title's rectangle: a 32-byte CFData of four doubles, in menu bar points.
#[allow(unsafe_code)]
fn first_title(titles: Raw) -> Option<MenuBarRect> {
    // SAFETY: `titles` is null or live, and the reader checks its type.
    let first = unsafe { cf::array_item(titles, 0) };
    // SAFETY: `first` is borrowed from `titles`, which stays live.
    let data = unsafe { cf::copy_data(first) }?;
    let mut doubles = data
        .get(..32)?
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| f64::from_le_bytes(*chunk));
    let mut next = || doubles.next().filter(|value| value.is_finite());
    Some(MenuBarRect {
        x: next()? as f32,
        y: next()? as f32,
        width: next()? as f32,
        height: next()? as f32,
    })
}

/// What the first bar dictionary and the attributes say. Whatever is missing, or not the type it
/// should be, is zero or `None`.
#[allow(unsafe_code)]
fn read_record(bars: Raw, attributes: Raw) -> MenuBarRecord {
    // SAFETY: `bars` is null or live, and the reader checks its type.
    let bar = unsafe { cf::array_item(bars, 0) };
    MenuBarRecord {
        image_window: window(value(bar, IMAGE_WINDOW)),
        inactive_image_window: window(value(bar, INACTIVE_IMAGE_WINDOW)),
        available_space: available_space(value(bar, AVAILABLE_SPACE)),
        flags: flags(value(bar, FLAGS)),
        revealed: flag(value(bar, REVEALED)),
        highlight: first_title(value(bar, TITLES)),
        tint: color(value(attributes, TINT)),
        reduce_transparency: flag(value(attributes, REDUCE_TRANSPARENCY)),
        increased_contrast: flag(value(attributes, INCREASED_CONTRAST)),
        rtl: flag(value(attributes, RTL)),
    }
}

abi! {
    // Big Sur 20G1443 (harness/macos-probe/trace/trace_skylight.c): (int cid, CFArrayRef bars, CFDictionaryRef attributes) -> int,
    // 0x3e9 for a NULL array, else 0. The server keeps one record per connection and draws the one of
    // the connection that owns the bar. Only the first bar is read: there is one display.
    fn SLSSetMenuBars(cid: ConnectionId, bars: Raw, attributes: Raw) -> i32 {
        if bars.is_null() {
            return NO_BARS;
        }
        let record = read_record(bars, attributes);
        with_logging(|| {
            tracing::debug!(
                cid = cid.0,
                image = record.image_window.0,
                inactive = record.inactive_image_window.0,
                available = ?record.available_space,
                flags = record.flags,
                revealed = record.revealed,
                highlight = ?record.highlight,
                tint = ?record.tint.map(Rgba8::to_u8_array),
                reduce_transparency = record.reduce_transparency,
                increased_contrast = record.increased_contrast,
                rtl = record.rtl,
                "SLSSetMenuBars"
            );
            skylight().set_menu_bars(record);
        });
        0
    }
    // Big Sur 20G1443 (harness/macos-probe/trace/trace_skylight.c): (int cid) -> CFStringRef (+1), the UUID of the display that has
    // the active menu bar. It is the one display's UUID, as the Spaces calls report it. Real macOS gave
    // FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF on its one-display VM.
    fn SLSCopyActiveMenuBarDisplayIdentifier(cid: ConnectionId) -> Raw {
        let identifier = display_identifier();
        with_logging(|| tracing::debug!(cid = cid.0, %identifier, "SLSCopyActiveMenuBarDisplayIdentifier"));
        cf::string(&identifier).into_raw()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(pairs: &[(&str, &cf::Object)]) -> cf::Object {
        let keys: Vec<cf::Object> = pairs.iter().map(|(key, _)| cf::string(key)).collect();
        let pairs: Vec<(&cf::Object, &cf::Object)> = keys
            .iter()
            .zip(pairs)
            .map(|(key, (_, value))| (key, *value))
            .collect();
        cf::dictionary(&pairs)
    }

    fn rect_bytes(rect: [f64; 4]) -> Vec<u8> {
        rect.iter().flat_map(|value| value.to_le_bytes()).collect()
    }

    #[test]
    fn a_bar_with_a_menu_open_is_read() {
        let title = cf::data(&rect_bytes([130.0, 0.0, 50.0, 24.0]));
        let bar = entries(&[
            ("menuBarImageWindow", &cf::number(120)),
            ("menuBarInactiveImageWindow", &cf::number(121)),
            ("menuBarStatusBarAvailableSpace", &cf::number(758)),
            ("menuBarFlags", &cf::number(2)),
            ("kSLMenuBarIsRevealedKey", &cf::number(1)),
            ("menuBarMenuTitlesArray", &cf::array(&[&title])),
        ]);
        let attributes = entries(&[
            ("kSLSMenuBarReduceTransparency", &cf::boolean(true)),
            ("menuBarRTL", &cf::number(0)),
        ]);
        let bars = cf::array(&[&bar]);
        let record = read_record(bars.as_raw(), attributes.as_raw());
        assert_eq!(
            record,
            MenuBarRecord {
                image_window: WindowId(120),
                inactive_image_window: WindowId(121),
                available_space: Some(DesktopLength::new(758)),
                flags: 2,
                revealed: true,
                highlight: Some(MenuBarRect {
                    x: 130.0,
                    y: 0.0,
                    width: 50.0,
                    height: 24.0
                }),
                tint: None,
                reduce_transparency: true,
                increased_contrast: false,
                rtl: false,
            }
        );
    }

    /// The contents `constant_exports.c` gives an exported CFString. It is compiled into the overlay
    /// only, not into this test, so its source is read.
    fn exported_string(name: &str) -> Option<&'static str> {
        include_str!("constant_exports.c").lines().find_map(|line| {
            if let Some(rest) = line.strip_prefix("DEFINE_SKYLIGHT_CFSTR_VALUE(") {
                let (exported, value) = rest.strip_suffix("\")")?.split_once(", \"")?;
                return (exported == name).then_some(value);
            }
            let exported = line
                .strip_prefix("DEFINE_SKYLIGHT_CFSTR(")?
                .strip_suffix(')')?;
            (exported == name).then_some(exported)
        })
    }

    #[test]
    fn the_exported_keys_are_the_ones_read_back() {
        for (exported, key) in [
            ("kSLMenuBarIsRevealedKey", REVEALED),
            ("kSLMenuBarTitleMaterialTintColorKey", TINT),
            ("kSLSMenuBarReduceTransparency", REDUCE_TRANSPARENCY),
            ("kSLSMenuBarIncreasedContrast", INCREASED_CONTRAST),
            ("kSLSMenuBarRTLKey", RTL),
        ] {
            assert_eq!(exported_string(exported), Some(key), "{exported}");
        }
    }

    #[test]
    fn missing_and_mistyped_keys_are_zero() {
        let bar = entries(&[
            ("menuBarImageWindow", &cf::string("not a window")),
            ("menuBarFlags", &cf::number(-1)),
            ("menuBarMenuTitlesArray", &cf::array(&[])),
        ]);
        let short = cf::data(&[0; 31]);
        let bars = cf::array(&[&bar]);
        let record = read_record(bars.as_raw(), std::ptr::null_mut());
        assert_eq!(
            record,
            MenuBarRecord {
                flags: u32::MAX,
                ..MenuBarRecord::default()
            }
        );
        assert_eq!(first_title(cf::array(&[&short]).as_raw()), None);
        // A bar array that is not an array has no first element.
        let record = read_record(cf::string("x").as_raw(), cf::string("y").as_raw());
        assert_eq!(record, MenuBarRecord::default());
    }
}
