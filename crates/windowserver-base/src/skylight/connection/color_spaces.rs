//! The color spaces clients register, which any client may ask for by identifier.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::connection::{
    CopyColorSpace, RegisterColorSpace, RegisterColorSpaceReply,
};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::replies::ArrayReply;

use crate::Backings;
use crate::limits::MAX_COLOR_SPACE_BYTES;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;

/// The serialized color space for an identifier: a recorded or a registered one.
impl Handler for CopyColorSpace {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let color_space = cx.server.color_spaces.get(self.id);
        let refusal = Reason::NoColorSpace(self.id).with(MigError::BadArguments);
        Ok(ArrayReply::new(color_space.ok_or(refusal)?))
    }
}

/// Register a color space and answer its identifier. An empty or unreadable property list, and one past the registry's
/// limits, get status 1000.
impl Handler for RegisterColorSpace {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let color_space = &self.color_space;
        let bytes = color_space.byte_len();
        // The size is checked before the bytes are read.
        if bytes > MAX_COLOR_SPACE_BYTES {
            return Err(Reason::LongColorSpace { bytes }.with(ReturnCode::CG_FAILURE));
        }
        if !color_space.is_readable() {
            return Err(Reason::UnreadableColorSpace { bytes }.with(ReturnCode::CG_FAILURE));
        }
        let Some(id) = cx.server.color_spaces.register(color_space) else {
            return Err(Reason::ColorSpaceLimit { bytes }.with(ReturnCode::CG_FAILURE));
        };
        Ok(RegisterColorSpaceReply { id })
    }
}
