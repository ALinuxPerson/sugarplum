use sugarplum_models::{
    ConnectionId, Desktop, DesktopRect, DisplayUuid, Pid, SpaceId, SpaceType, SpaceUuid, WindowId,
    WindowRole, WindowTags,
};
use sugarplum_skylight_protocol_base::fields::DisplayIdentifier;
use sugarplum_skylight_protocol_base::formats::plist::{Dictionary, Plist, Value};
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::*;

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

/// The attributes of a [`SpaceCreate`].
fn attributes(entries: &[(&str, Value)]) -> Plist {
    let entries = entries.iter().map(|(key, value)| (*key, value.clone()));
    Plist::write(&Value::Dictionary(Dictionary::from_iter(entries)))
}

#[test]
fn docks_space_is_made_from_its_attributes() {
    let create = |options, attributes| SpaceCreate {
        options,
        attributes,
    };
    // The recorded one, and Notification Center's with its process.
    let connection = SpaceCreateOptions::CONNECTION;
    let dock = attributes(&[("type", 3.into()), ("uuid", "dock".into())]);
    let request = create(connection, dock);
    let payload = request.encode();
    let message = Message::parse(&payload).unwrap();
    assert_eq!(message.header.size, 60);
    assert_eq!(SpaceCreate::decode(&message).as_ref(), Ok(&request));
    let want = NewSpace {
        kind: NewSpaceType::Known(SpaceType::Connection),
        identifier: "dock".into(),
        pids: vec![],
    };
    assert_eq!(request.new_space(), want);
    let with_pid = attributes(&[
        ("type", 3.into()),
        ("uuid", "NotificationCenter".into()),
        ("pid", Value::Array(vec![4321.into()])),
    ]);
    assert_eq!(create(connection, with_pid).new_space().pids, [Pid(4321)]);

    // The type a Space gets for the type that was asked for: a connection's is never one of the server's own.
    let kind = |options, asked: i32| {
        create(options, attributes(&[("type", asked.into())]))
            .new_space()
            .kind
    };
    let none = SpaceCreateOptions::empty();
    assert_eq!(
        [0, 1, 2, 3, 4, 5].map(|t| kind(connection, t)),
        [3, 3, 3, 3, 3, 5].map(NewSpaceType::from)
    );
    assert_eq!(
        [0, 1, 2, 3, 4, 5].map(|t| kind(none, t)),
        [0, 1, 2, 0, 4, 0].map(NewSpaceType::from)
    );

    // Attributes that are no dictionary, or have other types, count as none.
    for wrong in [
        Plist::default(),
        Plist::write(&Value::Array(vec![])),
        attributes(&[("type", "3".into()), ("uuid", 1.into()), ("pid", 1.into())]),
    ] {
        let want = NewSpace {
            kind: NewSpaceType::Known(SpaceType::Connection),
            identifier: String::new(),
            pids: vec![],
        };
        assert_eq!(create(connection, wrong).new_space(), want);
    }
    let reply = SpaceCreateReply {
        space: SpaceId(0xc),
    }
    .encode();
    assert_eq!(
        (reply.len(), values(&reply)),
        (44, vec![0xc, 0, 0, 0, 0, 0, 0, 0])
    );
}

#[test]
fn a_type_below_zero_is_none_of_the_servers_own() {
    let request = SpaceCreate {
        options: SpaceCreateOptions::empty(),
        attributes: attributes(&[("type", (-1).into())]),
    };
    assert_eq!(
        request.new_space().kind,
        NewSpaceType::Known(SpaceType::User)
    );
}

#[test]
fn the_managed_display_and_its_spaces_are_the_recorded_plists() {
    /// The list with one user Space that is shown, 214 bytes in the recording.
    #[rustfmt::skip]
    const DISPLAYS: &[&[u8]] = &[
        b"bplist00\xa1\x01\xd3\x02\x03\x04\x05\x0f\x11]Current SpaceVSpaces_\x10\x12Dis",
        b"play Identifier\xd5\x06\x07\x08\x09\x0a\x0b\x0b\x0c\x0d\x0eTid64^ManagedSpace",
        b"IDTwsidTtypeTuuid\x10\x01\x10\x01\x10\0P\xa1\x10\xd5\x06\x07\x08\x09\x0a\x0b\x0b\x0c\x0d\x0e_\x10$FFFF",
        b"FFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF\x08\x0a\x11\x1f&;FKZ_di",
        b"kmopr}\0\0\0\0\0\0\x01\x01\0\0\0\0\0\0\0\x12\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\xa4",
    ];
    let user = ManagedSpace {
        id: SpaceId(1),
        kind: SpaceType::User,
        uuid: None,
    };
    let ours = managed_displays(DisplayUuid::MAIN, user, &[user]);
    assert_eq!(
        ours.read().unwrap(),
        Plist::from(DISPLAYS.concat()).read().unwrap()
    );
    // Another Space has its UUID as text.
    let uuid = SpaceUuid::random();
    let second = ManagedSpace {
        id: SpaceId(2),
        uuid: Some(uuid),
        ..user
    };
    let two = managed_displays(DisplayUuid::MAIN, user, &[user, second]);
    let read = two.read().unwrap();
    let spaces = read.as_array().unwrap()[0].as_dictionary().unwrap();
    let spaces = spaces.get("Spaces").unwrap().as_array().unwrap();
    let written = spaces[1].as_dictionary().unwrap().get("uuid");
    assert_eq!(written.unwrap().as_string(), Some(&*uuid.to_string()));
    let reply = ArrayReply::<CopyManagedDisplaySpaces>::new(ours.clone()).encode();
    let message = Message::parse(&reply).unwrap();
    assert_eq!(message.header.size, 56);
    assert_eq!(message.body[8..], (ours.len() as u32).to_le_bytes());

    // The menu bar's display is a string at the root.
    let display = display_identifier(DisplayUuid::MAIN);
    assert_eq!(
        display.read().unwrap().as_string(),
        Some("FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF")
    );
}

#[test]
fn switching_on_activation_is_a_boolean_of_the_preferences() {
    let switches =
        |preferences| SetPreferencesForWorkspaces { preferences }.switches_on_activation();
    let key = "WorkspaceSwitchOnAppActivation";
    assert_eq!(switches(attributes(&[(key, true.into())])), Some(true));
    assert_eq!(switches(attributes(&[(key, 1.into())])), None);
    assert_eq!(switches(Plist::default()), None);
}

#[test]
fn windows_are_reassociated_by_a_list_out_of_line() {
    let request = ReassociateWindowsSpacesByGeometry {
        windows: vec![WindowId(0x50)],
    };
    let bytes = request.encode();
    let message = Message::parse(&bytes).unwrap();
    assert_eq!(
        (message.header.size, message.region(0)),
        (56, Some(&[0x50, 0, 0, 0][..]))
    );
    // The count is a number of windows, not of bytes.
    assert_eq!(message.body[message.body.len() - 4..], [1, 0, 0, 0]);
    assert_eq!(
        ReassociateWindowsSpacesByGeometry::decode(&message),
        Ok(request)
    );
}
