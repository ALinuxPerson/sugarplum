//! The recorded requests about the menu bar, decoded by [`decode`] and encoded again, and the record made of `SetMenuBars`.

use color::{AlphaColor, Rgba8};
use sugarplum_models::{
    DesktopLength, DisplayId, DisplayUuid, MenuBarRecord, MenuBarRect, MenuBarTitle, PortKind,
    SpaceId, WindowId,
};
use sugarplum_skylight_protocol::fields::DisplayIdentifier;
use sugarplum_skylight_protocol::menu_bar::*;
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::request::{Call, decode};
use sugarplum_skylight_protocol::routine::RequestMessage;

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

const fn title(x: f64, y: f64, width: f64, height: f64) -> MenuBarTitle {
    MenuBarTitle::new(euclid::point2(x, y), euclid::size2(width, height))
}

fn typed(payload: &[u8]) -> SetMenuBars {
    match decode(PortKind::Connection, SetMenuBars::ID, payload) {
        Ok(Call::MenuBar(MenuBarCall::MenuBars(request))) => request,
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
    let null = title(f64::INFINITY, f64::INFINITY, 0.0, 0.0);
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
                available_space: Some(DesktopLength::new(844)),
                titles: [title(158.0, 0.0, 52.0, 24.0), null],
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
        (
            0x2c2b_2a29,
            0x302f_2e2d,
            Some(DesktopLength::new(0x3433_3231))
        )
    );
    assert_eq!(bar.titles[0].origin.x.to_bits(), 0x3c3b_3a39_3837_3635);
    assert_eq!(bar.titles[1].size.height.to_bits(), 0x7473_7271_706f_6e6d);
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
fn any_available_space_and_title_encode_back_to_the_same_bytes() {
    // A NaN with a payload, minus infinity, a negative width and minus zero.
    let odd = "010000000000f8ff 000000000000f0ff 00000000000024c0 0000000000000080";
    for (space, typed_space, recorded) in [
        (-1, None, None),
        (-2, Some(-2), None),
        (i32::MIN, Some(i32::MIN), None),
        (0, Some(0), Some(0)),
    ] {
        let mut bar = hex(&[BAR, odd, NULL_RECT].concat());
        bar[48..52].copy_from_slice(&i32::to_le_bytes(space));
        let payload = request(&bar, 1);
        let decoded = typed(&payload);
        assert_eq!(decoded.encode(), payload);
        assert_eq!(
            decoded.bars[0].available_space,
            typed_space.map(DesktopLength::new)
        );
        assert_eq!(
            decoded.record().available_space,
            recorded.map(DesktopLength::new)
        );
    }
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
    request.bars[0].available_space = None;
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
        request.bars[0].titles[0] = title(158.0, 0.0, odd, 24.0);
        assert_eq!(request.record().highlight, None, "{odd}");
    }
}

#[test]
fn the_recorded_questions_about_the_bar_decode() {
    // Without arguments, a request is its header.
    let exists = [0, 24, 0, 0, 0, 29370_u32].map(u32::to_le_bytes).concat();
    // An inline string is its offset, its size with the NUL and its bytes, padded to a word.
    let rtl = [
        &[0, 80, 0, 0, 0, 29639, 0, 1, 0, 0x25_u32]
            .map(u32::to_le_bytes)
            .concat()[..],
        b"FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF\0\0\0\0",
    ]
    .concat();
    assert_eq!(rtl.len(), 80);
    let display = DisplayIdentifier::Uuid(DisplayUuid::MAIN);
    for (id, payload, want) in [
        (
            MenuBarExists::ID,
            exists,
            MenuBarCall::MenuBarExists(MenuBarExists),
        ),
        (
            GetMenuBarUsesRTLLayoutOnDisplayLegacy::ID,
            rtl,
            MenuBarCall::UsesRtlLayout(GetMenuBarUsesRTLLayoutOnDisplayLegacy { display }),
        ),
    ] {
        assert_eq!(want.encode(), payload);
        let decoded = decode(PortKind::Connection, id, &payload).unwrap();
        assert_eq!(decoded, Call::MenuBar(want));
    }
}
