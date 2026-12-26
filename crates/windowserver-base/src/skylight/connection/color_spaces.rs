//! The color spaces clients register, which any client may ask for by identifier.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::connection::{CopyColorSpace, RegisterColorSpace};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::replies::{ArrayReply, WordsReply};

use crate::Backings;
use crate::limits::MAX_COLOR_SPACE_BYTES;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

/// The serialized color space for an identifier: a recorded or a registered one.
impl Handler for CopyColorSpace {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let color_space = cx.server.color_spaces.get(self.id);
        Ok(ArrayReply::new(color_space.ok_or(MigError::BadArguments)?))
    }
}

/// Register a color space and answer its identifier. An empty or unreadable property list, and one past the registry's
/// limits, get status 1000.
impl Handler for RegisterColorSpace {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let color_space = &self.color_space;
        // The size is checked before the bytes are read.
        if color_space.byte_len() > MAX_COLOR_SPACE_BYTES || !color_space.is_readable() {
            peer_warn!(
                cx.server,
                cx.client,
                "color space refused",
                cid = cx.client.0,
                len = color_space.byte_len(),
                "color space refused: not a property list this server reads"
            );
            return Err(ReturnCode::CG_FAILURE.into());
        }
        let Some(id) = cx.server.color_spaces.register(color_space) else {
            peer_warn!(
                cx.server,
                cx.client,
                "color space limit",
                cid = cx.client.0,
                len = color_space.byte_len(),
                "color space refused: over a limit"
            );
            return Err(ReturnCode::CG_FAILURE.into());
        };
        Ok(WordsReply::new([id.0]))
    }
}
