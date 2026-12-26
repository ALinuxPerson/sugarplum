use euclid::{Rect, point2, size2};
use sugarplum_models::{DockOrientation, DockReason};
use sugarplum_skylight_protocol_base::routine::ReplyMessage;

use super::*;
use crate::tests::same_as;

/// Requests as Big Sur's WindowServer received them (recording `goal27-mig-paired`, the hex of
/// each kernel-delivered message, Calculator's connection where a routine has one) and the replies it built.
mod recorded {
    pub(super) const DOCK_RECT_REPLY: [u8; 60] = [
        0x12, 0x00, 0x00, 0x00, 0x3c, 0x00, 0x00, 0x00, 0x63, 0xc3, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x6b, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x42, 0x00, 0x80, 0x36, 0x44, 0x00,
        0x20, 0x95, 0x44, 0x00, 0x00, 0x8c, 0x42, 0x05, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00,
    ];
}

#[test]
fn the_dock_reply_is_four_floats_the_reason_and_the_orientation() {
    // Big Sur's Dock at the time: x 43, y 730, 1193 by 70 as floats, reason 5, orientation 2.
    let reply = GetDockRectWithReasonReply {
        rect: Rect::new(point2(43.0, 730.0), size2(1193.0, 70.0)),
        reason: DockReason(5),
        orientation: DockOrientation::Bottom,
    };
    let (ours, recorded) = same_as(
        &ReplyMessage::encode(&reply),
        &recorded::DOCK_RECT_REPLY,
        &[],
    );
    assert_eq!(ours, recorded);
}
