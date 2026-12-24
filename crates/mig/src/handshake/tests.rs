use sugarplum_models::{ConnectionId, MessageId, Pid};

use super::*;
use crate::message::Message;
use crate::routine::{ReplyMessage, RequestMessage};

#[test]
fn every_routine_is_in_the_table_under_its_name() {
    let name = |routine: Option<&crate::routine::Routine>| routine.map(|routine| routine.name);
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
