//! The window requests that are decoded by hand.

use sugarplum_models::{BackingType, MessageId};
use sugarplum_skylight_protocol_base::body::BodyReader;
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::{Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::routine::RequestMessage;
use zerocopy::little_endian::U32;

use super::{CreateWindow, SetWindowCornerMask, ShapeWindow};
use crate::replies::CreateWindowReply;

impl RequestMessage for ShapeWindow {
    const ID: MessageId = MessageId(29442);
    type Reply = ();

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let mut body = BodyReader::with_regions(message, 2)?;
        let wid = body.value()?;
        let mode = body.value()?;
        let flag = body.value()?;
        let shape = body.region(1)?;
        let _second = body.region(1)?;
        body.finish()?;
        Ok(Self {
            wid,
            shape: Region::decode(shape).map_err(|_| MigError::BadArguments)?,
            mode,
            flag,
        })
    }

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::request(Self::ID)
            .ndr()
            .value(self.wid)
            .value(self.mode)
            .value(self.flag)
            .counted_region(&self.shape.encode(), 1)
            .counted_region(&[], 1)
            .build()
    }
}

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

impl SetWindowCornerMask {
    /// How long the parameters are: three words and four doubles.
    const PARAMETERS: usize = 3 * size_of::<U32>() + 4 * size_of::<f64>();
}

impl RequestMessage for SetWindowCornerMask {
    const ID: MessageId = MessageId(29227);
    type Reply = ();

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let mut body = BodyReader::with_regions(message, 1)?;
        let wid = body.value()?;
        let mask = body.region(1)?.to_vec();
        let parameters = body.fixed::<[u8; Self::PARAMETERS]>()?.to_vec();
        body.finish()?;
        Ok(Self {
            wid,
            parameters,
            mask,
        })
    }

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::request(Self::ID)
            .ndr()
            .value(self.wid)
            .counted_region(&self.mask, 1)
            .body(&self.parameters)
            .build()
    }
}
