//! The color spaces clients register, which any client may ask for by identifier.

use sugarplum_models::{ColorSpaceId, ConnectionId, ReturnCode};
use sugarplum_skylight_protocol::connection::{
    CopyColorSpace, RegisterColorSpace, SerializedColorSpace,
};
use sugarplum_skylight_protocol::message::{MigError, status_reply};
use sugarplum_skylight_protocol::replies::{WordsReply, array_reply};
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};

use crate::limits::MAX_COLOR_SPACE_BYTES;
use crate::skylight::helpers::{Answer, reply};
use crate::{Backings, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// The serialized color space for an identifier: a recorded or a registered one.
    pub(crate) fn color_space(&self, id: ColorSpaceId) -> Answer {
        match self.color_spaces.get(id) {
            Some(color_space) => reply(array_reply::<CopyColorSpace>(color_space)),
            None => Err(MigError::BadArguments),
        }
    }

    /// Register a color space and answer its identifier. An empty or unreadable property list, and one past the
    /// registry's limits, get status 1000.
    pub(crate) fn register_color_space(
        &mut self,
        client: ConnectionId,
        color_space: &SerializedColorSpace,
    ) -> Vec<u8> {
        let refused = status_reply(RegisterColorSpace::ID, ReturnCode::CG_FAILURE);
        // The size is checked before the bytes are read.
        if color_space.byte_len() > MAX_COLOR_SPACE_BYTES || !color_space.is_readable() {
            peer_warn!(
                self,
                client,
                "color space refused",
                cid = client.0,
                len = color_space.byte_len(),
                "color space refused: not a property list this server reads"
            );
            return refused;
        }
        match self.color_spaces.register(color_space) {
            Some(id) => ReplyMessage::encode(&WordsReply::<RegisterColorSpace, 1>::new([id.0])),
            None => {
                peer_warn!(
                    self,
                    client,
                    "color space limit",
                    cid = client.0,
                    len = color_space.byte_len(),
                    "color space refused: over a limit"
                );
                refused
            }
        }
    }
}
