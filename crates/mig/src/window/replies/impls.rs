//! How the window replies are encoded, and what the routines' replies are made of.

use sugarplum_models::{ConnectionId, ReturnCode, WindowId, WindowPoint};
use zerocopy::little_endian::U32;

use super::base::words_routines;
use super::raw::CreateReplyBody;
use super::{
    BoolReply, CreateWindowReply, FindWindowReply, FoundWindow, MovementGroupReply,
    ResolutionReply, ShapeBoundsReply, WindowTransformReply, WordsReply, WordsRoutine,
};
use crate::body::Field;
use crate::message::{Disposition, MessageBuilder};
use crate::raw::BoolBody;
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::ArrayRoutine;
use crate::window::requests::{
    BlockWindowOrdering, CopyManagedDisplayForWindow, CreateWindow, FindWindow,
    GetWindowColorProfile, GetWindowDepth, GetWindowLevel, GetWindowMovementGroup, GetWindowOwner,
    GetWindowResolution, GetWindowRightHolder, GetWindowShapeBounds, GetWindowTags,
    GetWindowTransform, WindowRoutingRecordsForScreenLocation,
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
        let [a, b, c, d, tx, ty] = self.transform.to_array().map(Field::word);
        ReplyMessage::encode(&WordsReply::<GetWindowTransform, 7>::new([
            0, a, b, c, d, tx, ty,
        ]))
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
            .fixed(&BoolBody::from(self.value))
            .build()
    }
}

impl ReplyMessage for MovementGroupReply {
    type Request = GetWindowMovementGroup;

    fn encode(&self) -> Vec<u8> {
        let bytes: Vec<u8> = self
            .windows
            .iter()
            .flat_map(|window| window.0.to_le_bytes())
            .collect();
        MessageBuilder::reply_to(GetWindowMovementGroup::ID)
            .region(&bytes)
            .ndr()
            .value(bytes.len() as u32)
            .build()
    }
}

impl ReplyMessage for CreateWindowReply {
    type Request = CreateWindow;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(CreateWindow::ID)
            .port(self.state, Disposition::MoveSend)
            .fixed(&CreateReplyBody::from(self))
            .build()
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
