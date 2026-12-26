//! The requests about making and releasing windows that are decoded by hand.

use sugarplum_models::{BackingType, MessageId};
use sugarplum_skylight_protocol_base::body::BodyReader;
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::{Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::CreateWindow;
use crate::CreateWindowReply;

impl RequestMessage for CreateWindow {
    const ID: MessageId = MessageId(29463);
    type Reply = CreateWindowReply;

    /// The checks of the stub after those of [`sugarplum_skylight_protocol_base::body`], in its order: a backing type of 2,
    /// 3 or 5 (else status 1001), and a region that is present, not empty and readable (else status 1000).
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let mut body = BodyReader::with_regions(message, 1)?;
        let backing: i32 = body.value()?;
        let shape = body.region(1)?;
        let flags = body.value()?;
        let tags = body.value()?;
        let extra = body.value()?;
        body.finish()?;
        if !matches!(backing, 2 | 3 | 5) {
            return Err(MigError::CgIllegalArgument);
        }
        if shape.is_empty() {
            return Err(MigError::CgFailure);
        }
        Ok(Self {
            backing: BackingType::from(backing),
            shape: Region::decode(shape).map_err(|_| MigError::CgFailure)?,
            flags,
            tags,
            extra,
        })
    }

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::request(Self::ID)
            .ndr()
            .value(i32::from(self.backing))
            .counted_region(&self.shape.encode(), 1)
            .value(self.flags)
            .value(self.tags)
            .value(self.extra)
            .build()
    }
}
