//! The color spaces clients register, which any client may ask for by identifier.

use sugarplum_models::{ColorSpaceId, ConnectionId, ReturnCode};
use sugarplum_skylight_protocol::connection::{
    CopyColorSpace, RECORDED_COLOR_SPACES, RegisterColorSpace, SerializedColorSpace, array_reply,
    recorded_color_space,
};
use sugarplum_skylight_protocol::message::{MigError, status_reply};
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::window::WordsReply;
use sugarplum_windowserver_base::Backings;

use crate::MachWindowServer;
use crate::limits::{MAX_COLOR_SPACE_BYTES, MAX_COLOR_SPACES};
use crate::request::{Answer, reply};

/// The color spaces clients registered (`RegisterColorSpace`) besides the recorded ones. The registry is the session's and
/// keeps them for good, as any client may later ask for one by its identifier.
#[derive(Default)]
pub(crate) struct ColorSpaces {
    /// Each registered color space. Its identifier is its place here, counted from 1.
    registered: Vec<SerializedColorSpace>,
}

impl ColorSpaces {
    /// The identifier of `color_space`, registering it if it is new; `None` once the registry is
    /// full. A recorded color space keeps its recorded identifier. The identifiers given to others are provisional: Apple's
    /// are `CGColorSpaceGetIdentifier` values, whose derivation is not known.
    fn register(&mut self, color_space: &SerializedColorSpace) -> Option<ColorSpaceId> {
        if let Some(&id) = RECORDED_COLOR_SPACES
            .iter()
            .find(|&&id| recorded_color_space(id).as_ref() == Some(color_space))
        {
            return Some(id);
        }
        let at = if let Some(at) = self.registered.iter().position(|held| held == color_space) {
            at
        } else {
            let held: usize = self
                .registered
                .iter()
                .map(SerializedColorSpace::byte_len)
                .sum();
            if self.registered.len() >= MAX_COLOR_SPACES
                || held.saturating_add(color_space.byte_len()) > MAX_COLOR_SPACE_BYTES
            {
                return None;
            }
            self.registered.push(color_space.clone());
            self.registered.len() - 1
        };
        u32::try_from(at + 1).ok().map(ColorSpaceId)
    }

    /// The color space `id`.
    fn get(&self, id: ColorSpaceId) -> Option<SerializedColorSpace> {
        recorded_color_space(id).or_else(|| {
            let at = usize::try_from(id.0.checked_sub(1)?).ok()?;
            self.registered.get(at).cloned()
        })
    }
}

impl<B: Backings> MachWindowServer<B> {
    /// Register a color space and answer its identifier. An empty or unreadable property list, and one past the
    /// registry's limits, get status 1000.
    pub(super) fn register_color_space(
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

    /// The serialized color space for an identifier: a recorded or a registered one.
    pub(super) fn color_space(&self, id: ColorSpaceId) -> Answer {
        match self.color_spaces.get(id) {
            Some(color_space) => reply(array_reply::<CopyColorSpace>(color_space)),
            None => Err(MigError::BadArguments),
        }
    }
}
