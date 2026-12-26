//! How the hand-written replies about the place of a window are encoded, and what the routines' replies are made of.

use sugarplum_models::{DesktopRect, ReturnCode};
use sugarplum_skylight_protocol_base::body::{Field, double_rect};
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::replies::{WordsReply, WordsRoutine};
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};
use zerocopy::IntoBytes;
use zerocopy::little_endian::F64;

use super::{
    GetWindowSnappingRects2Reply, MAX_SNAPPING_RECTS, MovementGroupReply, SnappingRect,
    WindowTransformReply,
};
use crate::helpers::window_ids_reply;
use crate::{GetWindowMovementGroup, GetWindowSnappingRects2, GetWindowTransform};

impl ReplyMessage for WindowTransformReply {
    type Request = GetWindowTransform;

    fn encode(&self) -> Vec<u8> {
        let (options, numbers) = match self {
            Self::Main(transform) => (0, transform.to_array()),
            Self::Stored { options, transform } => (*options, transform.to_array()),
        };
        let [a, b, c, d, tx, ty] = numbers.map(Field::word);
        ReplyMessage::encode(&WordsReply::<GetWindowTransform, 7>::new([
            options, a, b, c, d, tx, ty,
        ]))
    }
}

impl GetWindowSnappingRects2Reply {
    /// The reply to `request`, which holds as many of `rects` and `screens` as the request has room for.
    #[must_use]
    pub fn new(
        request: &GetWindowSnappingRects2,
        mut rects: Vec<SnappingRect>,
        mut screens: Vec<DesktopRect>,
        bounds: Option<DesktopRect>,
    ) -> Self {
        let limit = |max: u64| {
            usize::try_from(max).map_or(MAX_SNAPPING_RECTS, |max| max.min(MAX_SNAPPING_RECTS))
        };
        let (total_rects, total_screens) = (rects.len() as u64, screens.len() as u64);
        rects.truncate(limit(request.max_rects));
        screens.truncate(limit(request.max_screens));
        Self {
            rects,
            total_rects,
            screens,
            total_screens,
            bounds,
        }
    }
}

impl ReplyMessage for GetWindowSnappingRects2Reply {
    type Request = GetWindowSnappingRects2;

    fn encode(&self) -> Vec<u8> {
        let rects: Vec<_> = self
            .rects
            .iter()
            .map(|snap| double_rect(snap.rect))
            .collect();
        let edges: Vec<_> = self.rects.iter().map(|snap| snap.edges.bits()).collect();
        let screens: Vec<_> = self.screens.iter().copied().map(double_rect).collect();
        let bounds = self
            .bounds
            .map_or([F64::from_bytes([0xff; 8]); 4], double_rect);
        MessageBuilder::reply_to(GetWindowSnappingRects2::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .value(rects.len() as u32)
            .body(rects.as_bytes())
            .list(&edges)
            .value(self.total_rects)
            .value(screens.len() as u32)
            .body(screens.as_bytes())
            .value(self.total_screens)
            .fixed(&bounds)
            .build()
    }
}

impl ReplyMessage for MovementGroupReply {
    type Request = GetWindowMovementGroup;

    fn encode(&self) -> Vec<u8> {
        window_ids_reply::<GetWindowMovementGroup>(&self.windows)
    }
}

impl WordsRoutine for GetWindowTransform {
    const REPLY_WORDS: usize = 7;
}
