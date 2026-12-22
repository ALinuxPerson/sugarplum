//! The routines of a window's backing: the memory Apple's client maps and draws a window into, and how it tells the
//! server what it drew.
//!
//! The server hands out two memory objects for a window: an info page whose first word is a generation
//! ([`GetWindowBackingInfo`]) and the pixels ([`GetWindowBackingPort`]). On every lock of the backing the client compares
//! that word with the one it cached and, if it differs, asks for the pixels again. It reports what it drew with
//! [`FlushRegion`], and [`SynchronizeWindowBackingStore`] is the barrier after which it may draw again.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired` and `-2`, `-3`, `-nohost`, decoded with
//! `harness/macos-probe/mig-samples.py`) and the disassembly of the server stubs in SkyLight 20G1443.

use sugarplum_models::{MessageId, PortHandle, Stride, WindowId, WindowLocal};
use zerocopy::little_endian::{U32, U64};
use zerocopy::{Immutable, IntoBytes, KnownLayout};

use crate::message::{Descriptor, Disposition, Message, MessageBuilder, MigError, NdrRecord};
use crate::region::Region;
use crate::routine::{ReplyMessage, RequestMessage};
use crate::window::{ndr_bytes, plain_words, words_request};

words_request! {
    /// `SynchronizeWindowBackingStore` (29286): 36 bytes, the window (960 samples). Reply: a status that is always 0, for a
    /// window that does not exist too. The client may draw into the backing again once it has the reply.
    SynchronizeWindowBackingStore = 29286 { wid: WindowId }
}
words_request! {
    /// `GetWindowBackingInfo` (29283): 36 bytes, the window (48 samples). Reply: [`GetWindowBackingInfoReply`].
    GetWindowBackingInfo = 29283 { wid: WindowId }
}
words_request! {
    /// `GetWindowBackingPort` (29284): 36 bytes, the window (96 samples). Reply: [`GetWindowBackingPortReply`].
    GetWindowBackingPort = 29284 { wid: WindowId }
}

/// `FlushRegion` (29281): the client drew into a window's backing (58 samples, all 36-byte regions). Complex, 60 bytes and no
/// reply port: one out-of-line region, the NDR record, the window and the region's byte count, which must be the
/// descriptor's size.
#[derive(Clone, Debug, PartialEq)]
pub struct FlushRegion {
    /// The window.
    pub wid: WindowId,
    /// What was drawn, in the window's coordinates; `None` (no bytes) is the whole window. Whether the client has already
    /// scaled it by the window's resolution is not known.
    pub shape: Option<Region<WindowLocal>>,
}

impl RequestMessage for FlushRegion {
    const ID: MessageId = MessageId(29281);

    /// Anything but one out-of-line region of the body's count of bytes is `MIG_TYPE_ERROR`; bytes that are not a region
    /// flush nothing, so they are refused (status 1000, which a request without a reply port is never sent).
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let [Descriptor::Ool { .. }] = message.descriptors[..] else {
            return Err(MigError::TypeError);
        };
        let [wid, count] = plain_words::<2>(message)?;
        let bytes = message
            .region(0)
            .filter(|bytes| bytes.len() == count as usize)
            .ok_or(MigError::TypeError)?;
        let shape = (!bytes.is_empty())
            .then(|| Region::decode(bytes))
            .transpose()
            .map_err(|_| MigError::CgFailure)?;
        Ok(Self {
            wid: WindowId(wid),
            shape,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let bytes = self.shape.as_ref().map_or_else(Vec::new, Region::encode);
        let mut body = ndr_bytes();
        body.extend(self.wid.0.to_le_bytes());
        body.extend((bytes.len() as u32).to_le_bytes());
        MessageBuilder::request(Self::ID)
            .region(&bytes)
            .body(&body)
            .build()
    }
}

/// The reply to [`GetWindowBackingInfo`]: complex, 40 bytes, one port (`MOVE_SEND`) to the info page and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetWindowBackingInfoReply {
    /// The memory object the client maps read-only; its first word is the backing's generation.
    pub info: PortHandle,
}

impl ReplyMessage for GetWindowBackingInfoReply {
    type Request = GetWindowBackingInfo;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetWindowBackingInfo::ID)
            .port(self.info, Disposition::MoveSend)
            .build()
    }
}

/// The body of [`GetWindowBackingPortReply`], after its port descriptor.
#[repr(C)]
#[derive(IntoBytes, Immutable, KnownLayout)]
struct BackingPortBody {
    ndr: NdrRecord,
    size: U64,
    row_bytes: U32,
    has_alpha: u8,
    pad: [u8; 3],
}

/// The reply to [`GetWindowBackingPort`]: complex, 64 bytes, one port (`MOVE_SEND`) to the pixels, then the NDR record,
/// the size, the bytes per row and whether the window has alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetWindowBackingPortReply {
    /// The memory object the client maps read-write.
    pub pixels: PortHandle,
    /// How many bytes the client maps.
    pub size: u64,
    /// Bytes per row of the pixels.
    pub row_bytes: Stride,
    /// Whether the window has an alpha channel: what `SetWindowHasAlpha` sets and `GetWindowHasAlpha` returns. It was 1
    /// in 96 of 96 recorded replies; its meaning is read from WindowServer, where `__XGetWindowBackingPort` returns bit 0
    /// of the same byte of the backing that `_WSWindowSetHasAlpha` sets and `__XGetWindowHasAlpha` returns.
    pub has_alpha: bool,
}

impl ReplyMessage for GetWindowBackingPortReply {
    type Request = GetWindowBackingPort;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetWindowBackingPort::ID)
            .port(self.pixels, Disposition::MoveSend)
            .fixed(&BackingPortBody {
                ndr: NdrRecord::LITTLE_ENDIAN,
                size: self.size.into(),
                row_bytes: self.row_bytes.0.into(),
                has_alpha: u8::from(self.has_alpha),
                pad: [0; 3],
            })
            .build()
    }
}

/// A decoded request of a window's backing.
#[derive(Clone, Debug, PartialEq)]
pub enum BackingCall {
    /// [`SynchronizeWindowBackingStore`].
    Synchronize(SynchronizeWindowBackingStore),
    /// [`GetWindowBackingInfo`].
    Info(GetWindowBackingInfo),
    /// [`GetWindowBackingPort`].
    Port(GetWindowBackingPort),
    /// [`FlushRegion`].
    Flush(FlushRegion),
}

impl BackingCall {
    /// Decode a request that passed the generic check, or `None` if `id` is not one of these.
    ///
    /// # Errors
    ///
    /// Returns the error the stub would reply when the arguments are wrong.
    pub fn decode(id: MessageId, message: &Message<'_>) -> Option<Result<Self, MigError>> {
        match id {
            SynchronizeWindowBackingStore::ID => {
                Some(SynchronizeWindowBackingStore::decode(message).map(Self::Synchronize))
            }
            GetWindowBackingInfo::ID => Some(GetWindowBackingInfo::decode(message).map(Self::Info)),
            GetWindowBackingPort::ID => Some(GetWindowBackingPort::decode(message).map(Self::Port)),
            FlushRegion::ID => Some(FlushRegion::decode(message).map(Self::Flush)),
            _ => None,
        }
    }

    /// The request as the relay forwards it.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Synchronize(request) => request.encode(),
            Self::Info(request) => request.encode(),
            Self::Port(request) => request.encode(),
            Self::Flush(request) => request.encode(),
        }
    }
}
