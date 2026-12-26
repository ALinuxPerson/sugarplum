use sugarplum_models::{ConnectionId, MessageId, Pid};
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage, Routine};

use super::*;

#[test]
fn every_routine_is_in_the_table_under_its_name() {
    let name = |routine: Option<&Routine>| routine.map(|routine| routine.name);
    assert_eq!(name(GetSessionPort::routine()), Some("GetSessionPort"));
    assert_eq!(
        name(GetCoreGraphicsServerVersion::routine()),
        Some("GetCoreGraphicsServerVersion")
    );
    assert_eq!(
        name(NewConnectionPort::routine()),
        Some("NewConnectionPort")
    );
    assert_eq!(
        name(ConnectionGetPidAndVersion::routine()),
        Some("ConnectionGetPIDAndVersion")
    );
}

#[test]
fn replies_carry_their_requests_id_plus_100() {
    let id = |reply: Vec<u8>| Message::parse(&reply).unwrap().header.id;
    assert_eq!(
        id(ReplyMessage::encode(&GetSessionPortReply)),
        MessageId(29110)
    );
    assert_eq!(
        id(ReplyMessage::encode(&NewConnectionPortReply {
            cid: ConnectionId(1)
        })),
        MessageId(29900)
    );
}

#[test]
fn every_field_of_a_reply_has_its_own_place() {
    fn body(reply: &impl ReplyMessage) -> Vec<u8> {
        Message::parse(&reply.encode()).unwrap().body[8..].to_vec()
    }
    assert_eq!(
        body(&GetCoreGraphicsServerVersionReply {
            version: ServerVersion(0x0403_0201),
            unknown: UnknownWord(0x0807_0605),
            session_flag: UnknownWord(0x0c0b_0a09),
        }),
        [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
    );
    assert_eq!(
        body(&NewConnectionPortReply {
            cid: ConnectionId(0x0403_0201)
        }),
        [1, 2, 3, 4]
    );
    assert_eq!(
        body(&ConnectionGetPidAndVersionReply {
            pid: Pid(0x0403_0201),
            version: UnknownWord(0x0807_0605),
        }),
        [0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]
    );
}

#[test]
fn whole_replies_name_the_relays_ports() {
    fn payload<const N: usize>(words: [u32; N]) -> Vec<u8> {
        words.map(u32::to_le_bytes).concat()
    }
    // `PortHandle::SESSION` and `CONNECTION`, sent with `MAKE_SEND`.
    let (complex, make_send) = (0x8000_0000, 0x14_0000);
    let (session, connection) = (0xffff_fffe, 0xffff_ffff);
    let version = GetCoreGraphicsServerVersionReply {
        version: ServerVersion(2),
        unknown: UnknownWord(3),
        session_flag: UnknownWord(4),
    };
    #[rustfmt::skip]
    let expected = [
        complex, 60, 0, 0, 0, 29100, 1,
        session, 0, make_send,
        0, 1, 2, 3, 4,
    ];
    assert_eq!(version.encode(), payload(expected));
    let port = NewConnectionPortReply {
        cid: ConnectionId(2),
    };
    #[rustfmt::skip]
    let expected = [
        complex, 52, 0, 0, 0, 29900, 1,
        connection, 0, make_send,
        0, 1, 2,
    ];
    assert_eq!(port.encode(), payload(expected));
    let pid = ConnectionGetPidAndVersionReply {
        pid: Pid(2),
        version: UnknownWord(3),
    };
    let expected = [0, 44, 0, 0, 0, 29901, 0, 1, 0, 2, 3];
    assert_eq!(pid.encode(), payload(expected));
}
