//! The routines about Spaces.

use sugarplum_models::{DisplayUuid, PortKind, SpaceId, SpaceMask, SpaceType, WindowId};
use sugarplum_skylight_protocol::formats::plist::{Dictionary, Plist, Value};
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::session::ArrayReply;
use sugarplum_skylight_protocol::spaces::{
    AddWindowsToSpaces, CopyManagedDisplaySpaces, ManagedSpace, SpaceCreate, SpaceCreateOptions,
    managed_displays,
};

use crate::support::{
    ask, client_with_window, connect, reply, retcode, send, server, status, word,
};

#[test]
fn the_spaces_are_answered_from_the_spaces_model() {
    use sugarplum_skylight_protocol::connection::{CopySpaces, CopySpacesForWindows};
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1200);
    let ids = |answer: &[u8]| -> Vec<u64> {
        let message = Message::parse(answer).unwrap();
        // The reply is an out-of-line array of u64 ids and then the NDR record and the number of ids.
        let bytes = message.region(0).unwrap();
        assert_eq!(
            u32::from_le_bytes(message.body[8..12].try_into().unwrap()) as usize,
            bytes.len() / 8
        );
        bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|id| u64::from_le_bytes(*id))
            .collect()
    };
    let spaces = reply(&send(
        &mut server,
        client,
        1200,
        30,
        PortKind::Connection,
        &RequestMessage::encode(&CopySpaces {
            mask: SpaceMask::from_bits_retain(0x0008_0007),
        }),
    ));
    assert_eq!(ids(&spaces), [1]);
    // A window that was never added to a Space is in the current one.
    let request = CopySpacesForWindows {
        mask: SpaceMask::from_bits_retain(0x0001_0007),
        windows: vec![wid],
    };
    let for_windows = reply(&send(
        &mut server,
        client,
        1200,
        31,
        PortKind::Connection,
        &RequestMessage::encode(&request),
    ));
    assert_eq!(ids(&for_windows), [1]);
    // A Space of the connection's own that holds the window too: only a mask that names such Spaces has both ids.
    let create = SpaceCreate {
        options: SpaceCreateOptions::CONNECTION,
        attributes: Plist::write(&Value::Dictionary(Dictionary::default())),
    };
    let made = ask(&mut server, client, 1200, 33, &create.encode());
    let second = SpaceId(word(&made, 12).into());
    let add = AddWindowsToSpaces {
        windows: vec![wid],
        spaces: vec![SpaceId::USER, second],
    };
    assert_eq!(status(&mut server, client, 1200, &add), 0);
    for (mask, expected) in [
        (request.mask, vec![SpaceId::USER.0]),
        (SpaceMask::ALL, vec![SpaceId::USER.0, second.0]),
    ] {
        let windows = vec![wid];
        for payload in [
            CopySpaces { mask }.encode(),
            CopySpacesForWindows { mask, windows }.encode(),
        ] {
            let listed = ask(&mut server, client, 1200, 34, &payload);
            assert_eq!(ids(&listed), expected);
        }
    }
    // A count that disagrees with the array is refused.
    let mut bad = RequestMessage::encode(&request);
    let at = bad.len() - 4 - 4;
    let count_at =
        Message::parse(&bad).unwrap().body.as_ptr() as usize - bad.as_ptr() as usize + 12;
    assert_ne!(at, 0);
    bad[count_at..count_at + 4].copy_from_slice(&2u32.to_le_bytes());
    let refused = reply(&send(
        &mut server,
        client,
        1200,
        32,
        PortKind::Connection,
        &bad,
    ));
    // MIG_TYPE_ERROR, as in the stub.
    assert_eq!(retcode(&refused), -300);
}

#[test]
fn the_managed_display_shows_the_user_space_and_can_switch_to_no_other() {
    let mut server = server();
    let client = connect(&mut server, 1200, "com.apple.dock");
    let create = SpaceCreate {
        options: SpaceCreateOptions::CONNECTION,
        attributes: Plist::write(&Value::Dictionary(Dictionary::default())),
    };
    assert_eq!(status(&mut server, client, 1200, &create), 0);
    let user = ManagedSpace {
        id: SpaceId::USER,
        kind: SpaceType::User,
        uuid: None,
    };
    let displays = managed_displays(DisplayUuid::MAIN, user, &[user]);
    assert_eq!(
        ask(
            &mut server,
            client,
            1200,
            5,
            &CopyManagedDisplaySpaces.encode()
        ),
        ArrayReply::<CopyManagedDisplaySpaces>::new(displays).encode()
    );
}

#[test]
fn reassociating_windows_with_spaces_changes_nothing() {
    use sugarplum_skylight_protocol::spaces::ReassociateWindowsSpacesByGeometry;
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1200);
    let before = server.server().spaces_for_windows(SpaceMask::all(), &[wid]);
    let request = ReassociateWindowsSpacesByGeometry {
        windows: vec![wid, WindowId(999)],
    };
    assert_eq!(status(&mut server, client, 1200, &request), 0);
    let after = server.server().spaces_for_windows(SpaceMask::all(), &[wid]);
    assert_eq!(after, before);
}
