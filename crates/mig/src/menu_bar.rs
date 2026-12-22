//! `SetMenuBars`: what an app tells the server about its menu bar.
//!
//! The layout is from the disassembly of the client's `SLSSetMenuBars` and the server's stub in SkyLight 20G1443, and
//! agrees with the 42 samples of the Big Sur recordings, 32 of which have the array of bars.

use color::{AlphaColor, Srgb};
use sugarplum_models::{
    DesktopLength, DisplayId, MenuBarRecord, MenuBarRect, MessageId, SpaceId, WindowId,
};
use zerocopy::little_endian::{F32, F64, I32, U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use crate::message::{Descriptor, Message, MessageBuilder, MigError, NdrRecord};
use crate::routine::RequestMessage;

/// `SetMenuBars` (29490, 112 bytes, no reply port): the app's menu bars (`SLSSetMenuBars`). Complex: one out-of-line array
/// of 116-byte bars, then the NDR record, the number of bars and the attributes.
#[derive(Clone, Debug, PartialEq)]
pub struct SetMenuBars {
    /// The bars: one in every sample.
    pub bars: Vec<MenuBar>,
    /// What applies to all of them.
    pub attributes: MenuBarAttributes,
}

/// One bar of [`SetMenuBars`]. A window that the app did not name is [`WindowId::NONE`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuBar {
    /// `menuBarImageWindow` and its variants.
    pub image: MenuBarImage,
    /// `menuBarInactiveImageWindow` and its variants.
    pub inactive_image: MenuBarImage,
    /// `menuBarFlags`: 2 in every sample.
    pub flags: u32,
    /// `menuBarDisplayID`.
    pub display: DisplayId,
    /// `menuBarSpaceID`, 0 if absent.
    pub space: SpaceId,
    /// `menuBarReveal`, or 1 or 0 for `kSLMenuBarIsRevealedKey`.
    pub reveal: f32,
    /// `kSLMenuBarRevealDurationKey`, as sent. Its unit is not established: it is 0 in every sample.
    pub reveal_duration: f32,
    /// `menuBarStatusBarAvailableSpace` in points, -1 if absent.
    pub available_space: i32,
    /// The highlighted titles in bar points, each x, y, width and height as sent; `CGRectNull` for none. The client fills
    /// the second only when there are exactly two.
    pub titles: [[f64; 4]; 2],
}

/// The windows that hold a bar's titles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuBarImage {
    /// The window.
    pub window: WindowId,
    /// `kSLMenuBarImageWindowLight`.
    pub light: WindowId,
    /// `kSLMenuBarImageWindowDark`.
    pub dark: WindowId,
}

/// The attributes of [`SetMenuBars`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuBarAttributes {
    /// `menuBarFullScreenFillWindow`, [`WindowId::NONE`] if absent.
    pub full_screen_fill_window: WindowId,
    /// `menuBarFullScreenAppleWindow`, [`WindowId::NONE`] if absent.
    pub full_screen_apple_window: WindowId,
    /// `menuBarFilter`, 0 for none.
    pub filter: u32,
    /// `menuBarActiveMaterial`, -1 for none.
    pub active_material: i32,
    /// `menuBarInactiveMaterial`, -1 for none.
    pub inactive_material: i32,
    /// `menuBarTitleMaterial`, -1 for none.
    pub title_material: i32,
    /// `menuBarTitleMaterialTintColor`, all 0 if the app gave no color.
    pub title_tint: AlphaColor<Srgb>,
    /// `kSLSMenuBarHasHiddenUserspaceBarKey`.
    pub hidden_userspace_bar: bool,
    /// `menuBarRTL`.
    pub rtl: bool,
    /// `kSLSMenuBarIncreasedContrast`.
    pub increased_contrast: bool,
    /// `kSLSMenuBarReduceTransparency`.
    pub reduce_transparency: bool,
}

/// A boolean as the client sends it: one byte, the only one the stub reads, and padding.
#[derive(Clone, Copy, FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawBool {
    value: u8,
    pad: [u8; 3],
}

impl RawBool {
    const fn get(self) -> bool {
        self.value != 0
    }
}

impl From<bool> for RawBool {
    fn from(value: bool) -> Self {
        Self {
            value: value.into(),
            pad: [0; 3],
        }
    }
}

/// The message body after the descriptor.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawBody {
    ndr: NdrRecord,
    count: U32,
    full_screen_fill_window: U32,
    full_screen_apple_window: U32,
    filter: U32,
    active_material: I32,
    inactive_material: I32,
    title_material: I32,
    title_tint: [F32; 4],
    hidden_userspace_bar: RawBool,
    rtl: RawBool,
    increased_contrast: RawBool,
    reduce_transparency: RawBool,
}
const _: () = assert!(size_of::<RawBody>() == 68);

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawImage {
    window: U32,
    light: U32,
    dark: U32,
}

/// One element of the out-of-line array. Its fields are not naturally aligned.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawBar {
    image: RawImage,
    inactive_image: RawImage,
    flags: U32,
    display: U32,
    space: U64,
    reveal: F32,
    reveal_duration: F32,
    available_space: I32,
    titles: [[F64; 4]; 2],
}
const _: () = assert!(size_of::<RawBar>() == 116 && align_of::<RawBar>() == 1);

impl From<&RawImage> for MenuBarImage {
    fn from(raw: &RawImage) -> Self {
        Self {
            window: WindowId(raw.window.get()),
            light: WindowId(raw.light.get()),
            dark: WindowId(raw.dark.get()),
        }
    }
}

impl From<MenuBarImage> for RawImage {
    fn from(image: MenuBarImage) -> Self {
        Self {
            window: image.window.0.into(),
            light: image.light.0.into(),
            dark: image.dark.0.into(),
        }
    }
}

impl From<&RawBar> for MenuBar {
    fn from(raw: &RawBar) -> Self {
        Self {
            image: (&raw.image).into(),
            inactive_image: (&raw.inactive_image).into(),
            flags: raw.flags.get(),
            display: DisplayId(raw.display.get()),
            space: SpaceId(raw.space.get()),
            reveal: raw.reveal.get(),
            reveal_duration: raw.reveal_duration.get(),
            available_space: raw.available_space.get(),
            titles: raw.titles.map(|title| title.map(F64::get)),
        }
    }
}

impl From<&MenuBar> for RawBar {
    fn from(bar: &MenuBar) -> Self {
        Self {
            image: bar.image.into(),
            inactive_image: bar.inactive_image.into(),
            flags: bar.flags.into(),
            display: bar.display.0.into(),
            space: bar.space.0.into(),
            reveal: bar.reveal.into(),
            reveal_duration: bar.reveal_duration.into(),
            available_space: bar.available_space.into(),
            titles: bar.titles.map(|title| title.map(F64::new)),
        }
    }
}

impl SetMenuBars {
    /// The bar as the server keeps it: the first one, as there is one display, and the attributes.
    ///
    /// Nothing uses the light and dark windows, the full screen windows, the materials, the filter, the display, the Space,
    /// the reveal duration, the second title or the hidden bar flag yet.
    #[must_use]
    pub fn record(&self) -> MenuBarRecord {
        // All 0 is no color.
        let title_tint = self.attributes.title_tint;
        let tint = (title_tint.components != [0.0; 4]).then(|| title_tint.to_rgba8());
        let attributes = MenuBarRecord {
            tint,
            reduce_transparency: self.attributes.reduce_transparency,
            increased_contrast: self.attributes.increased_contrast,
            rtl: self.attributes.rtl,
            ..MenuBarRecord::default()
        };
        let Some(bar) = self.bars.first() else {
            return attributes;
        };
        let [x, y, width, height] = bar.titles[0].map(|value| value as f32);
        // `CGRectNull` has an infinite origin. Checked as `f32`, which a large `f64` overflows.
        let highlight = [x, y, width, height]
            .iter()
            .all(|value| value.is_finite())
            .then_some(MenuBarRect {
                x,
                y,
                width,
                height,
            });
        MenuBarRecord {
            image_window: bar.image.window,
            inactive_image_window: bar.inactive_image.window,
            available_space: (bar.available_space >= 0)
                .then(|| DesktopLength::new(bar.available_space)),
            flags: bar.flags,
            revealed: bar.reveal != 0.0,
            highlight,
            ..attributes
        }
    }
}

impl RequestMessage for SetMenuBars {
    const ID: MessageId = MessageId(29490);

    /// A descriptor that is not out of line, and a region that is not exactly the body's count of bars, are
    /// `MIG_TYPE_ERROR`. (The stub lets a region end in part of a bar, which the client never sends.)
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        match message.descriptors[..] {
            [Descriptor::Ool { .. }] => {}
            [Descriptor::Port { .. }] => return Err(MigError::TypeError),
            _ => return Err(MigError::BadArguments),
        }
        let (body, _) =
            RawBody::read_from_prefix(message.body).map_err(|_| MigError::BadArguments)?;
        let bars = message
            .region(0)
            .and_then(|bytes| <[RawBar]>::ref_from_bytes(bytes).ok())
            .filter(|bars| bars.len() == body.count.get() as usize)
            .ok_or(MigError::TypeError)?;
        Ok(Self {
            bars: bars.iter().map(MenuBar::from).collect(),
            attributes: MenuBarAttributes {
                full_screen_fill_window: WindowId(body.full_screen_fill_window.get()),
                full_screen_apple_window: WindowId(body.full_screen_apple_window.get()),
                filter: body.filter.get(),
                active_material: body.active_material.get(),
                inactive_material: body.inactive_material.get(),
                title_material: body.title_material.get(),
                title_tint: AlphaColor::new(body.title_tint.map(F32::get)),
                hidden_userspace_bar: body.hidden_userspace_bar.get(),
                rtl: body.rtl.get(),
                increased_contrast: body.increased_contrast.get(),
                reduce_transparency: body.reduce_transparency.get(),
            },
        })
    }

    fn encode(&self) -> Vec<u8> {
        let bars: Vec<RawBar> = self.bars.iter().map(RawBar::from).collect();
        let attributes = &self.attributes;
        MessageBuilder::request(Self::ID)
            .region(bars.as_bytes())
            .fixed(&RawBody {
                ndr: NdrRecord::LITTLE_ENDIAN,
                count: (bars.len() as u32).into(),
                full_screen_fill_window: attributes.full_screen_fill_window.0.into(),
                full_screen_apple_window: attributes.full_screen_apple_window.0.into(),
                filter: attributes.filter.into(),
                active_material: attributes.active_material.into(),
                inactive_material: attributes.inactive_material.into(),
                title_material: attributes.title_material.into(),
                title_tint: attributes.title_tint.components.map(F32::new),
                hidden_userspace_bar: attributes.hidden_userspace_bar.into(),
                rtl: attributes.rtl.into(),
                increased_contrast: attributes.increased_contrast.into(),
                reduce_transparency: attributes.reduce_transparency.into(),
            })
            .build()
    }
}

#[cfg(test)]
mod tests {
    use color::Rgba8;
    use sugarplum_models::PortKind;

    use super::*;
    use crate::request::{Call, decode};
    use crate::window::WindowCall;

    /// The body after the descriptor of all 42 recorded requests, with one bar.
    const BODY: &str = "0000000001000000 01000000 00000000 00000000 00000000 ffffffff ffffffff ffffffff \
                        00000000 e1e0e03e f6f5753f 0000803f 00000000 00000000 00000000 01000000";
    /// A bar in the recording `goal27-mig-paired-3`, up to its titles.
    const BAR: &str = "39000000 00000000 00000000 3a000000 00000000 00000000 02000000 c0c5815b \
                       0000000000000000 0000803f 00000000 4c030000";
    /// The title at (158, 0), 52 by 24.
    const TITLE: &str = "0000000000c06340 0000000000000000 0000000000004a40 0000000000003840";
    const NULL_RECT: &str = "000000000000f07f 000000000000f07f 0000000000000000 0000000000000000";

    fn hex(text: &str) -> Vec<u8> {
        let digits: String = text.split_whitespace().collect();
        (0..digits.len() / 2)
            .map(|at| u8::from_str_radix(&digits[at * 2..at * 2 + 2], 16).unwrap())
            .collect()
    }

    /// A request with this region and the recorded body, whose count is replaced by `count`.
    fn request(region: &[u8], count: u32) -> Vec<u8> {
        let mut body = hex(BODY);
        body[8..12].copy_from_slice(&count.to_le_bytes());
        // Header: complex, 112 bytes, id 29490; one out-of-line descriptor at offset 0 of the blob.
        let mut request = hex(
            "00000080 70000000 00000000 00000000 00000000 32730000 01000000 0000000000000000 01010001",
        );
        request.extend((region.len() as u32).to_le_bytes());
        request.extend(body);
        assert_eq!(request.len(), 112);
        request.extend(region);
        request
    }

    fn typed(payload: &[u8]) -> SetMenuBars {
        match decode(PortKind::Connection, SetMenuBars::ID, payload) {
            Ok(Call::Window(WindowCall::MenuBars(request))) => request,
            other => panic!("{other:?}"),
        }
    }

    fn refused(payload: &[u8]) -> MigError {
        decode(PortKind::Connection, SetMenuBars::ID, payload)
            .unwrap_err()
            .error()
    }

    #[test]
    fn the_recorded_bar_decodes_with_and_without_a_menu_open_and_encodes_back() {
        let open = request(&hex(&[BAR, TITLE, NULL_RECT].concat()), 1);
        let decoded = typed(&open);
        assert_eq!(decoded.encode(), open);
        let null = [f64::INFINITY, f64::INFINITY, 0.0, 0.0];
        let image = |window| MenuBarImage {
            window: WindowId(window),
            ..MenuBarImage::default()
        };
        assert_eq!(
            decoded,
            SetMenuBars {
                bars: vec![MenuBar {
                    image: image(0x39),
                    inactive_image: image(0x3a),
                    flags: 2,
                    display: DisplayId(0x5b81_c5c0),
                    space: SpaceId(0),
                    reveal: 1.0,
                    reveal_duration: 0.0,
                    available_space: 844,
                    titles: [[158.0, 0.0, 52.0, 24.0], null],
                }],
                attributes: MenuBarAttributes {
                    full_screen_fill_window: WindowId::NONE,
                    full_screen_apple_window: WindowId::NONE,
                    filter: 0,
                    active_material: -1,
                    inactive_material: -1,
                    title_material: -1,
                    title_tint: AlphaColor::new([0.0, 0.439_215_7, 0.960_784_3, 1.0]),
                    hidden_userspace_bar: false,
                    rtl: false,
                    increased_contrast: false,
                    reduce_transparency: true,
                },
            }
        );
        let record = MenuBarRecord {
            image_window: WindowId(0x39),
            inactive_image_window: WindowId(0x3a),
            available_space: Some(DesktopLength::new(844)),
            flags: 2,
            revealed: true,
            highlight: Some(MenuBarRect {
                x: 158.0,
                y: 0.0,
                width: 52.0,
                height: 24.0,
            }),
            tint: Some(Rgba8::from_u8_array([0, 112, 245, 255])),
            reduce_transparency: true,
            increased_contrast: false,
            rtl: false,
        };
        assert_eq!(decoded.record(), record);

        let closed = request(&hex(&[BAR, NULL_RECT, NULL_RECT].concat()), 1);
        let decoded = typed(&closed);
        assert_eq!(decoded.encode(), closed);
        assert_eq!(decoded.bars[0].titles, [null, null]);
        assert_eq!(
            decoded.record(),
            MenuBarRecord {
                highlight: None,
                ..record
            }
        );
    }

    #[test]
    fn every_field_is_read_from_its_own_offset() {
        // Bars whose bytes count up from 1, and a body whose bytes after the count count up from 0x40.
        let region: Vec<u8> = (1..=116).chain(1..=116).collect();
        let mut payload = request(&region, 2);
        for (value, byte) in (0x40..).zip(&mut payload[56..96]) {
            *byte = value;
        }
        payload[96..112].copy_from_slice(&hex("01000000 00000000 01000000 00000000"));
        let decoded = typed(&payload);
        assert_eq!(decoded.encode(), payload);
        let bar = decoded.bars[1];
        assert_eq!(decoded.bars[0], bar);
        assert_eq!(
            (bar.image.window, bar.image.light, bar.image.dark),
            (
                WindowId(0x0403_0201),
                WindowId(0x0807_0605),
                WindowId(0x0c0b_0a09)
            )
        );
        assert_eq!(
            (
                bar.inactive_image.window,
                bar.inactive_image.light,
                bar.inactive_image.dark
            ),
            (
                WindowId(0x100f_0e0d),
                WindowId(0x1413_1211),
                WindowId(0x1817_1615)
            )
        );
        assert_eq!(
            (bar.flags, bar.display, bar.space),
            (
                0x1c1b_1a19,
                DisplayId(0x201f_1e1d),
                SpaceId(0x2827_2625_2423_2221)
            )
        );
        assert_eq!(
            (
                bar.reveal.to_bits(),
                bar.reveal_duration.to_bits(),
                bar.available_space
            ),
            (0x2c2b_2a29, 0x302f_2e2d, 0x3433_3231)
        );
        assert_eq!(bar.titles[0][0].to_bits(), 0x3c3b_3a39_3837_3635);
        assert_eq!(bar.titles[1][3].to_bits(), 0x7473_7271_706f_6e6d);
        let attributes = decoded.attributes;
        assert_eq!(
            (
                attributes.full_screen_fill_window,
                attributes.full_screen_apple_window,
                attributes.filter
            ),
            (WindowId(0x4342_4140), WindowId(0x4746_4544), 0x4b4a_4948)
        );
        assert_eq!(
            (
                attributes.active_material,
                attributes.inactive_material,
                attributes.title_material
            ),
            (0x4f4e_4d4c, 0x5352_5150, 0x5756_5554)
        );
        assert_eq!(attributes.title_tint.components[0].to_bits(), 0x5b5a_5958);
        assert_eq!(attributes.title_tint.components[3].to_bits(), 0x6766_6564);
        assert_eq!(
            (attributes.hidden_userspace_bar, attributes.rtl),
            (true, false)
        );
        assert_eq!(
            (
                attributes.increased_contrast,
                attributes.reduce_transparency
            ),
            (true, false)
        );
    }

    #[test]
    fn a_region_of_another_size_than_the_count_is_a_type_error() {
        let bar = hex(&[BAR, NULL_RECT, NULL_RECT].concat());
        for (region, count) in [
            (&bar[..], 0),
            (&bar[..], 2),
            (&bar[..], u32::MAX),
            (&bar[..115], 1),
            (&[&bar[..], &[0]].concat(), 1),
            (&[], 1),
        ] {
            let payload = request(region, count);
            assert_eq!(
                refused(&payload),
                MigError::TypeError,
                "{} bytes for {count} bars",
                region.len()
            );
        }
        // A region the blob does not hold whole.
        let mut truncated = request(&bar, 1);
        truncated.pop();
        assert_eq!(
            decode(PortKind::Connection, SetMenuBars::ID, &truncated).ok(),
            None
        );
        // A port in place of the array.
        let mut port = request(&bar, 1);
        port[38] = 17;
        port[39] = 0;
        assert_eq!(refused(&port), MigError::TypeError);
    }

    #[test]
    fn no_bars_leave_the_attributes() {
        let payload = request(&[], 0);
        let decoded = typed(&payload);
        assert_eq!(decoded.encode(), payload);
        assert_eq!(decoded.bars, []);
        assert_eq!(
            decoded.record(),
            MenuBarRecord {
                tint: Some(Rgba8::from_u8_array([0, 112, 245, 255])),
                reduce_transparency: true,
                ..MenuBarRecord::default()
            }
        );
    }

    #[test]
    fn absent_and_odd_values_are_kept_out_of_the_record() {
        let mut request = typed(&request(&hex(&[BAR, TITLE, NULL_RECT].concat()), 1));
        request.bars[0].available_space = -1;
        request.bars[0].reveal = 0.0;
        request.attributes.title_tint = AlphaColor::new([0.0; 4]);
        let record = request.record();
        assert_eq!(
            (record.available_space, record.revealed, record.tint),
            (None, false, None)
        );
        request.attributes.title_tint = AlphaColor::new([-1.0, 2.0, f32::NAN, 0.5]);
        assert_eq!(
            request.record().tint.map(Rgba8::to_u8_array),
            Some([0, 255, 0, 128])
        );
        for odd in [f64::NAN, f64::NEG_INFINITY, 1e300] {
            request.bars[0].titles[0] = [158.0, 0.0, odd, 24.0];
            assert_eq!(request.record().highlight, None, "{odd}");
        }
    }
}
