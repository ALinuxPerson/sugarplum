use sugarplum_models::{
    ConnectionId, Desktop, DesktopRect, DisplayUuid, SpaceId, SpaceType, WindowId, WindowRole,
    WindowTags,
};

use super::*;
use crate::formats::region::Region;
use crate::message::Message;
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::ArrayReply;

/// The body of a reply after the NDR record and the status, which is 0.
fn values(reply: &[u8]) -> Vec<u8> {
    let body = Message::parse(reply).unwrap().body;
    assert_eq!(body[8..12], [0; 4]);
    body[12..].to_vec()
}

#[test]
fn the_space_replies_are_the_recorded_ones() {
    // Space 1 is a user Space, and the main display shows it.
    let user = space_type_reply(SpaceType::User);
    assert_eq!((user.len(), values(&user)), (40, vec![0; 4]));
    let current = current_space_reply(SpaceId(1));
    assert_eq!(current.len(), 44);
    assert_eq!(values(&current), [1, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn a_spaces_name_is_an_inline_string() {
    // The recorded reply, whose uninitialized bytes (the string's offset word and padding) are 0 here.
    let unnamed = space_name_reply("");
    assert_eq!(unnamed.len(), 48);
    assert_eq!(values(&unnamed), [0, 1, 0].map(u32::to_le_bytes).concat());
    let named = space_name_reply("Work");
    assert_eq!(named.len(), 52);
    assert_eq!(values(&named), *b"\0\0\0\0\x05\0\0\0Work\0\0\0\0");
    // 0x3ff bytes would end inside an `é`, so the name is cut before it.
    let long = space_name_reply(&"é".repeat(0x300));
    assert_eq!(values(&long)[4..8], 0x3ff_u32.to_le_bytes());
    assert_eq!(long.len(), 44 + 0x400);
}

#[test]
fn a_displays_identifier_is_its_uuid_or_any_other_text() {
    let main = "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF";
    for (text, want) in [
        (main, DisplayIdentifier::Uuid(DisplayUuid::MAIN)),
        ("Main", DisplayIdentifier::Other("Main".into())),
        (
            &main.to_lowercase(),
            DisplayIdentifier::Other(main.to_lowercase()),
        ),
    ] {
        let identifier = DisplayIdentifier::from(text.to_string());
        assert_eq!(identifier, want);
        assert_eq!(identifier.to_string(), text);
    }
}

#[test]
fn a_displays_identifier_names_the_display_apples_server_finds() {
    let uuid = |text: &str| DisplayIdentifier::from(text.to_string()).uuid();
    let other: DisplayUuid = "A4DA117B-2067-4430-8001-000000000001".parse().unwrap();
    assert_eq!(uuid(&other.to_string()), Some(other));
    assert_eq!(uuid(&other.to_string().to_lowercase()), Some(other));
    for main in ["Main", "00000000-0000-0000-0000-000000000000"] {
        assert_eq!(uuid(main), Some(DisplayUuid::MAIN));
    }
    for none in ["", "main", "Displays"] {
        assert_eq!(uuid(none), None);
    }
}

#[test]
fn a_role_window_is_named_after_its_displays_text() {
    // No recording has this request: the bytes are what the client's disassembly writes for Finder's call.
    let request = |display: &str, role, wid| ManagedDisplaySetRoleWindow {
        display: DisplayIdentifier::from(display.to_string()),
        role,
        wid,
    };
    let desktop = request("Main", WindowRole::Desktop, WindowId(0xfb));
    let words = [0, 60, 0, 0, 0, 29577, 0, 1, 0, 5].map(u32::to_le_bytes);
    let bytes = [
        &words.concat()[..],
        b"Main\0\0\0\0",
        &[1, 0, 0xfb_u32].map(u32::to_le_bytes).concat(),
    ]
    .concat();
    assert_eq!(desktop.encode(), bytes);
    // The smallest and the largest request the table allows.
    let empty = request("", WindowRole::Other(1 << 32), WindowId::NONE);
    let uuid = request(&"A".repeat(0x7f), WindowRole::Desktop, WindowId(1));
    for (request, size) in [(desktop, 60), (empty, 56), (uuid, 180)] {
        let payload = request.encode();
        assert_eq!(payload.len(), size);
        let message = Message::parse(&payload).unwrap();
        assert_eq!(ManagedDisplaySetRoleWindow::decode(&message), Ok(request));
    }
}

#[test]
fn the_revealed_bar_is_four_unaligned_doubles() {
    let bar = DesktopRect::new(0, 0, 1280, 24);
    let reply = ReplyMessage::encode(&GetRevealedMenuBarBoundsReply { bounds: Some(bar) });
    assert_eq!(reply.len(), 68);
    // The recorded words: 1280.0 is 0x40940000_00000000 and 24.0 is 0x40380000_00000000.
    let words = [0, 0, 0, 0, 0, 0x4094_0000, 0, 0x4038_0000_u32];
    assert_eq!(values(&reply), words.map(u32::to_le_bytes).concat());
    let none = ReplyMessage::encode(&GetRevealedMenuBarBoundsReply { bounds: None });
    let words = [0, 0x7ff0_0000, 0, 0x7ff0_0000, 0, 0, 0, 0_u32];
    assert_eq!(values(&none), words.map(u32::to_le_bytes).concat());
}

#[test]
fn a_window_list_names_its_spaces_out_of_line() {
    let request = CopyWindowsWithOptionsAndTags {
        cid: ConnectionId(7),
        spaces: vec![SpaceId(1), SpaceId(1 << 32)],
        options: WindowListOptions::from_bits_retain(0x2a2),
        set: WindowTags::bit(40),
        clear: WindowTags::default(),
    };
    let payload = request.encode();
    let message = Message::parse(&payload).unwrap();
    assert_eq!(message.header.size, 80);
    let ids = [1, 0, 0, 1_u32].map(u32::to_le_bytes).concat();
    assert_eq!(message.region(0), Some(&ids[..]));
    let body = [7, 2, 0x2a2, 0, 0x100, 0, 0_u32]
        .map(u32::to_le_bytes)
        .concat();
    assert_eq!(message.body[8..], body);
    assert_eq!(CopyWindowsWithOptionsAndTags::decode(&message), Ok(request));
}

#[test]
fn a_spaces_shape_is_asked_for_and_answered_as_recorded() {
    // `goal27-mig-paired-3`: Space 1 has all of the 1280x800 display.
    let request = SpaceCopyManagedShape { space: SpaceId(1) };
    let recorded = [0, 40, 0, 0, 0, 29562, 0, 1, 1, 0_u32]
        .map(u32::to_le_bytes)
        .concat();
    assert_eq!(request.encode(), recorded);
    let message = Message::parse(&recorded).unwrap();
    assert_eq!(SpaceCopyManagedShape::decode(&message), Ok(request));

    let display = euclid::Box2D::new(euclid::point2(0, 0), euclid::point2(1280, 800));
    let region = Region::<Desktop>::from_box(display).encode();
    let reply = ArrayReply::<SpaceCopyManagedShape>::new(region).encode();
    let message = Message::parse(&reply).unwrap();
    assert_eq!(message.header.size, 56);
    let words = [0x8000_0000, 2, 0, 4, 0, 0x500, 0x320, 2, 0x7fff_ffff_u32];
    assert_eq!(
        message.region(0),
        Some(&words.map(u32::to_le_bytes).concat()[..])
    );
    assert_eq!(message.body[8..], 36_u32.to_le_bytes());
}
