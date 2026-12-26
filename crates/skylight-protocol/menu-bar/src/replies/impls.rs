//! How the bounds of the menu bar are encoded, and what the routines' replies are made of.

use sugarplum_skylight_protocol_base::body::double_rect;
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::replies::ArrayRoutine;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};
use zerocopy::little_endian::F64;

use super::GetRevealedMenuBarBoundsReply;
use crate::{CopyActiveMenuBarDisplayIdentifier, GetRevealedMenuBarBounds};

// The count is the byte length: 80 in the recorded reply.
impl ArrayRoutine for CopyActiveMenuBarDisplayIdentifier {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}

impl ReplyMessage for GetRevealedMenuBarBoundsReply {
    type Request = GetRevealedMenuBarBounds;

    fn encode(&self) -> Vec<u8> {
        let rect = self.bounds.map_or(
            [f64::INFINITY, f64::INFINITY, 0.0, 0.0].map(F64::new),
            double_rect,
        );
        MessageBuilder::reply_to(GetRevealedMenuBarBounds::ID)
            .ndr()
            .value(sugarplum_models::ReturnCode::SUCCESS.0)
            .fixed(&rect)
            .build()
    }
}
