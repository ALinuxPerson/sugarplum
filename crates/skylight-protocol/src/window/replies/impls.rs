//! How the window replies that `reply!` does not declare are encoded, and what the routines' replies are made of.

use sugarplum_models::{ConnectionId, DesktopRect, ReturnCode, WindowId, WindowPoint};
use zerocopy::IntoBytes;
use zerocopy::little_endian::{F64, U32};

use super::base::{MAX_SNAPPING_RECTS, window_ids_reply, words_routines};
use super::{
    BoolReply, FindWindowReply, FoundWindow, GetWindowSnappingRects2Reply, MovementGroupReply,
    OrderingGroupReply, ResolutionReply, ShapeBoundsReply, SnappingRect, WindowTransformReply,
    WordsReply, WordsRoutine,
};
use crate::body::Field;
use crate::formats::plist::Plist;
use crate::message::MessageBuilder;
use crate::raw::double_rect;
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::ArrayRoutine;
use crate::window::requests::{
    BlockWindowOrdering, CopyManagedDisplayForWindow, FindWindow, GetWindowColorProfile,
    GetWindowDepth, GetWindowLevel, GetWindowMovementGroup, GetWindowOrderingGroup, GetWindowOwner,
    GetWindowResolution, GetWindowRightHolder, GetWindowShapeBounds, GetWindowSnappingRects2,
    GetWindowTags, GetWindowTransform, WindowRoutingRecordsForScreenLocation,
};

impl<R: WordsRoutine, const N: usize> WordsReply<R, N> {
    /// A reply with these words; `N` must be the routine's [`WordsRoutine::REPLY_WORDS`], which is checked when this compiles.
    #[must_use]
    pub const fn new(words: [u32; N]) -> Self {
        const { assert!(N == R::REPLY_WORDS) };
        Self {
            words,
            request: std::marker::PhantomData,
        }
    }
}

impl<R: WordsRoutine, const N: usize> ReplyMessage for WordsReply<R, N> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(R::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .fixed(&self.words.map(U32::new))
            .build()
    }
}

impl ReplyMessage for FindWindowReply {
    type Request = FindWindow;

    fn encode(&self) -> Vec<u8> {
        let found = self.0.unwrap_or(FoundWindow {
            wid: WindowId::NONE,
            owner: ConnectionId(0),
            point: WindowPoint::new(i32::MIN, i32::MIN),
        });
        MessageBuilder::reply_to(FindWindow::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .value(found.point.to_array())
            .value(found.wid)
            .value(found.owner)
            .build()
    }
}

// The count is the byte length: 165 in the recorded replies.
impl ArrayRoutine for WindowRoutingRecordsForScreenLocation {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}

impl ReplyMessage for ResolutionReply {
    type Request = GetWindowResolution;

    fn encode(&self) -> Vec<u8> {
        ReplyMessage::encode(&WordsReply::<GetWindowResolution, 1>::new([self
            .resolution
            .word()]))
    }
}

impl ReplyMessage for ShapeBoundsReply {
    type Request = GetWindowShapeBounds;

    fn encode(&self) -> Vec<u8> {
        let word = |value: i32| u32::from_le_bytes(value.to_le_bytes());
        ReplyMessage::encode(&WordsReply::<GetWindowShapeBounds, 4>::new([
            word(self.rect.origin.x),
            word(self.rect.origin.y),
            self.rect.size.width,
            self.rect.size.height,
        ]))
    }
}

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

impl<R> BoolReply<R> {
    /// A reply with this value.
    #[must_use]
    pub const fn new(value: bool) -> Self {
        Self {
            value,
            request: std::marker::PhantomData,
        }
    }
}

impl<R: RequestMessage> ReplyMessage for BoolReply<R> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(R::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .value(self.value)
            .build()
    }
}

impl ReplyMessage for MovementGroupReply {
    type Request = GetWindowMovementGroup;

    fn encode(&self) -> Vec<u8> {
        window_ids_reply::<GetWindowMovementGroup>(&self.windows)
    }
}

impl ReplyMessage for OrderingGroupReply {
    type Request = GetWindowOrderingGroup;

    fn encode(&self) -> Vec<u8> {
        window_ids_reply::<GetWindowOrderingGroup>(&self.windows)
    }
}

words_routines! {
    BlockWindowOrdering = 1,
    GetWindowLevel = 1,
    GetWindowResolution = 1,
    GetWindowDepth = 1,
    GetWindowColorProfile = 1,
    GetWindowTags = 2,
    GetWindowOwner = 3,
    GetWindowRightHolder = 1,
    GetWindowShapeBounds = 4,
    CopyManagedDisplayForWindow = 4,
    GetWindowTransform = 7,
}
