//! How the hand-written replies about the events of a window are encoded, and what the routines' replies are made of.

use sugarplum_models::{ConnectionId, ReturnCode, WindowId, WindowPoint};
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::replies::ArrayRoutine;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::{FindWindowReply, FoundWindow};
use crate::{FindWindow, WindowRoutingRecordsForScreenLocation};

impl ReplyMessage for FindWindowReply {
    type Request = FindWindow;

    fn encode(&self) -> Vec<u8> {
        let found = self.0.unwrap_or(FoundWindow {
            wid: WindowId::NONE,
            owner: ConnectionId(0),
            point: WindowPoint::new(i32::MIN, i32::MIN),
        });
        MessageBuilder::reply_to(FindWindow::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .value(found.point.to_array())
            .value(found.wid)
            .value(found.owner)
            .build()
    }
}

// The count is the byte length: 165 in the recorded replies.
impl ArrayRoutine for WindowRoutingRecordsForScreenLocation {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}
