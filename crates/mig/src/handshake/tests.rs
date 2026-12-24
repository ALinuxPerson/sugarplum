use sugarplum_models::{ConnectionId, MessageId};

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
