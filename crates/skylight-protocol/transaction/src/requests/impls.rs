//! How a transaction's request is decoded and encoded.

use sugarplum_models::MessageId;
use sugarplum_skylight_protocol_base::body::BodyReader;
use sugarplum_skylight_protocol_base::message::{Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::{MAX_INLINE_LIST, TransactionCommitAsync};

impl RequestMessage for TransactionCommitAsync {
    const ID: MessageId = MessageId(29629);
    type Reply = ();

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let mut body = BodyReader::with_regions(message, 1)?;
        let inline = body.bytes(MAX_INLINE_LIST)?;
        let out_of_line = body.region(1)?;
        body.finish()?;
        let list = match (inline, out_of_line) {
            (list, []) | ([], list) if !list.is_empty() => list,
            _ => return Err(MigError::CgIllegalArgument),
        };
        Ok(Self {
            list: list.to_vec(),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let (inline, out_of_line) = if self.list.len() > MAX_INLINE_LIST {
            (&[][..], &self.list[..])
        } else {
            (&self.list[..], &[][..])
        };
        // The client does not clear its message, so the padding is 0xaa in every sample.
        let padding = inline.len().next_multiple_of(4) - inline.len();
        MessageBuilder::request(Self::ID)
            .region(out_of_line)
            .ndr()
            .value(inline.len() as u32)
            .body(inline)
            .body(&[0xaa; 4][..padding])
            .value(out_of_line.len() as u32)
            .build()
    }
}
