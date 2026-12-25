//! The routines about Spaces.

use sugarplum_mig::message::Message;
use sugarplum_mig::routine::RequestMessage;
use sugarplum_models::{Pid, PortKind, Seq, SpaceMask, SpaceType, WindowId};
use sugarplum_protocol::{ClientMessage, Header};

use crate::support::{client_with_window, reply, retcode, send, server, status};

#[test]
fn the_spaces_are_answered_from_the_spaces_model() {
    use sugarplum_mig::connection::{CopySpaces, CopySpacesForWindows};
    use sugarplum_models::SpaceId;
    use sugarplum_protocol::spaces;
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
    // A second Space that holds the window too: two ids.
    let mut change = |request: spaces::Request| -> Vec<u8> {
        let payload = spaces::encode(&request).unwrap();
        let header = Header {
            pid: Pid(1200),
            seq: Seq(33),
        };
        let len = payload.len() as u32;
        let mut fx = server.handle(client, header, ClientMessage::Spaces { len }, &payload);
        fx.deliveries.pop().expect("a reply").payload
    };
    let second: SpaceId =
        spaces::decode(&change(spaces::Request::Create(SpaceType::User))).unwrap();
    change(spaces::Request::AddWindows {
        windows: vec![wid],
        spaces: vec![SpaceId::USER, second],
    });
    for payload in [
        RequestMessage::encode(&CopySpaces {
            mask: SpaceMask::from_bits_retain(0x0008_0007),
        }),
        RequestMessage::encode(&request),
    ] {
        let two = reply(&send(
            &mut server,
            client,
            1200,
            34,
            PortKind::Connection,
            &payload,
        ));
        assert_eq!(ids(&two), [SpaceId::USER.0, second.0]);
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
fn reassociating_windows_with_spaces_changes_nothing() {
    use sugarplum_mig::spaces::ReassociateWindowsSpacesByGeometry;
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
