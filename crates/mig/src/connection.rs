//! The connection-level routines a client calls around its windows: event coalescing, update batching, hot keys,
//! connection properties, cursors, show/hide requests between processes, color spaces and the display seed.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired-3` and `-nohost`, decoded with
//! `harness/macos-probe/mig-samples.py`). Each type says what is understood and what is a recorded constant, with
//! the number of samples. A request that the recordings show without a reply port (header bits `0x1100`) gets no
//! reply from the server whatever this module could build: the relay passes a zero token.

use num_enum::IntoPrimitive;
use sugarplum_models::{
    ColorSpaceId, EventMask, MessageId, PortHandle, ProcessSerialNumber, ReturnCode, SessionId,
    SpaceMask, SymbolicHotKey, WindowId, WindowLocal, WindowTags,
};

use crate::message::{Descriptor, Disposition, Message, MessageBuilder, MigError};
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::{ArrayReply, ArrayRoutine};
use crate::window::{
    BoolReply, WordsReply, bare_request, inline_string, key_at, name_request, ndr_bytes,
    words_request,
};

words_request! {
    /// `CoalesceEventsInMask` (29408): by its name, which events the server may coalesce for this connection (34 samples,
    /// `0x20000000` in 8 of 8). The mask is not understood: nothing recorded shows that its bits are those of an
    /// [`EventMask`]. Reply: a status.
    CoalesceEventsInMask = 29408 { mask: u32 }
}
words_request! {
    /// `DisableUpdateForConnection` (29236): stop the connection's window updates from reaching the screen until
    /// [`ReenableUpdateForConnectionSync`] (279 samples, the first word is 1 in 72 of 72: a count, probably of the
    /// connection's updates to disable). No reply port. The server counts them and does not batch anything yet.
    DisableUpdateForConnection = 29236 { count: u32 }
}
/// `ReenableUpdateForConnectionSync` (29238): the counterpart of [`DisableUpdateForConnection`] (279 samples). Complex: two
/// port descriptors (a null one and a send right, both `MOVE_SEND`), which the relay turns into handles and this type
/// does not interpret, then one word (0 to 5 and more, a count or token, not understood). The second descriptor's name
/// varies in all 72 samples (a send right the client made); the first is null in all of them. No reply port in any of its 279 recorded requests: it is never answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReenableUpdateForConnectionSync {
    /// The send right of the second descriptor, as the relay names it.
    pub port: PortHandle,
    /// Not understood.
    pub token: u32,
}

impl RequestMessage for ReenableUpdateForConnectionSync {
    const ID: MessageId = MessageId(29238);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        Ok(Self {
            port: message.port(1).ok_or(MigError::TypeError)?,
            token: crate::window::plain_words::<1>(message)?[0],
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut body = ndr_bytes();
        body.extend(self.token.to_le_bytes());
        MessageBuilder::request(Self::ID)
            .port(PortHandle::NULL, Disposition::MoveSend)
            .port(self.port, Disposition::MoveSend)
            .body(&body)
            .build()
    }
}
words_request! {
    /// `SetSymbolicHotKeyWithOption` (29409): enable or disable a symbolic hot key (56 samples). Four words:
    /// `kind` (2 to 5), 0, the hot key number (`0xa3`, `0xa4`, `0xaf`, `0xb0`, `0xbd`: Big Sur's `CGSSymbolicHotKey`
    /// numbers) and an option (0 or 1). Their meanings are from the names and are not confirmed. Reply: a status.
    SetSymbolicHotKeyWithOption = 29409 { kind: u32, zero: u32, hot_key: SymbolicHotKey, option: u32 }
}
words_request! {
    /// `DisplayChangedSeedCheckValidity` (29672): whether a display-changed seed is still current (52 samples, seed 4).
    /// Reply: [`BoolReply`], true in 12 of 12.
    DisplayChangedSeedCheckValidity = 29672 { seed: sugarplum_models::DisplayChangedSeed }
}
words_request! {
    /// `CompleteServiceReq` (29341): an app says it has done a show or hide request (3 samples: the request id `0xc` and a
    /// 0). No reply port in any of its 10 recorded requests: it is never answered.
    CompleteServiceReq = 29341 { id: u32, zero: u32 }
}
words_request! {
    /// `AppShowHideOp` (29343): ask another process to show or hide (10 samples). Three words: the operation (7 in 6
    /// requests, 2 in 4: not decoded), and the target's process serial number, high word (0) then low (`0x2f02f` TextEdit, `0x33033`
    /// Calculator). Reply: a status. All 10 requests have a reply port; the recordings have no `rep` for them. The server queues
    /// a service request for the target.
    AppShowHideOp = 29343 { op: u32, psn: sugarplum_models::ProcessSerialNumber }
}
words_request! {
    /// `CopyColorSpace` (29854, session port): the serialized color space the client registered under an identifier
    /// (50 samples, two identifiers: `0x7ba06ee3` and `0xdf7d28d9`). Reply: [`ArrayReply`] of a binary plist (3834 and
    /// 61 bytes).
    CopyColorSpace = 29854 { id: ColorSpaceId }
}
words_request! {
    /// `GetOnScreenWindowCount` (29268): how many of a connection's windows are on screen (96 samples; 36 bytes, the
    /// connection id). Connection id 0 asks for all windows, and any client may ask about any connection. Reply:
    /// [`WordsReply`] of one word, the count.
    GetOnScreenWindowCount = 29268 { cid: sugarplum_models::ConnectionId }
}
words_request! {
    /// `IsSymbolicHotKeyEnabled` (29813, session port): whether a symbolic hot key is enabled (29 samples, ids `0xa4` and
    /// `0x3c`). Reply: [`WordsReply`] of one word: 1, or 0 for a disabled key and for an id above [`LAST_SYMBOLIC_HOT_KEY`].
    IsSymbolicHotKeyEnabled = 29813 { hot_key: SymbolicHotKey }
}
/// The highest symbolic hot key id the stubs of [`IsSymbolicHotKeyEnabled`] and [`GetSymbolicHotKeyRepresentation`] know.
pub const LAST_SYMBOLIC_HOT_KEY: SymbolicHotKey = SymbolicHotKey(0xbd);

words_request! {
    /// `GetSymbolicHotKeyRepresentation` (29822, session port): what a symbolic hot key is pressed with (24 samples, all id
    /// `0xa4`). Reply: [`GetSymbolicHotKeyRepresentationReply`], or status 1007 alone for an id above
    /// [`LAST_SYMBOLIC_HOT_KEY`].
    GetSymbolicHotKeyRepresentation = 29822 { hot_key: SymbolicHotKey }
}

/// What a symbolic hot key is pressed with, and so what the parameters of a [`HotKeyRepresentation`] are. The numbers and
/// meanings are read from the server's binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoPrimitive)]
#[repr(u32)]
pub enum HotKeyKind {
    /// A key: its character, its virtual key code and the modifiers.
    Key = 1,
    /// A mouse button.
    MouseButton = 2,
    /// Modifiers alone: probably those that must be up, then those that must be down. The third parameter stays 0.
    Modifiers = 3,
}

/// How a symbolic hot key is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotKeyRepresentation {
    /// What it is pressed with.
    pub kind: HotKeyKind,
    /// Which key, button or modifiers, as [`HotKeyKind`] says.
    pub parameters: [u32; 3],
    /// A flags word, 8 for `0xa4`. Its meaning is not known.
    pub flags: u32,
}

/// The reply to [`GetSymbolicHotKeyRepresentation`], 88 bytes: a status of 0 and a 52-byte structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSymbolicHotKeyRepresentationReply {
    /// The hot key asked about.
    pub hot_key: SymbolicHotKey,
    /// Its representation.
    pub representation: HotKeyRepresentation,
}

impl ReplyMessage for GetSymbolicHotKeyRepresentationReply {
    type Request = GetSymbolicHotKeyRepresentation;

    fn encode(&self) -> Vec<u8> {
        let HotKeyRepresentation {
            kind,
            parameters: [first, second, third],
            flags,
        } = self.representation;
        // The last word is 1 for a mouse button and 0 for the other kinds.
        let button = u32::from(kind == HotKeyKind::MouseButton);
        let words = [
            self.hot_key.0,
            first,
            second,
            third,
            0,
            0,
            0,
            0,
            0,
            0,
            flags,
            kind.into(),
            button,
        ];
        ReplyMessage::encode(&WordsReply::<GetSymbolicHotKeyRepresentation, 13>::new(
            words,
        ))
    }
}

words_request! {
    /// `GetWindowListWithTags` (29266): a connection's windows by their tags, front to back (44 samples; 60 bytes, both masks
    /// 0 and the on-screen flag 1 in every one). Connection id 0 asks for all windows, and any client may ask about any
    /// connection. A window is listed if any one bit of `any_set` is set in its first 64 tags and any one bit of `any_clear`
    /// is clear in them; a mask of 0 takes every window. Reply: [`GetWindowListWithTagsReply`].
    GetWindowListWithTags = 29266 {
        cid: sugarplum_models::ConnectionId,
        max: u32,
        on_screen: bool,
        any_set: WindowTags,
        any_clear: WindowTags,
    }
}

/// The most windows the server lists in a [`GetWindowListWithTagsReply`], whatever the request's maximum.
pub const MAX_LISTED_WINDOWS: u32 = 1024;

/// The reply to [`GetWindowListWithTags`]: a status that is always 0, the number of windows, their ids inline and the number
/// again (44 bytes and 4 for each window).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetWindowListWithTagsReply {
    /// The windows, front to back: at most [`MAX_LISTED_WINDOWS`].
    pub windows: Vec<WindowId>,
}

impl ReplyMessage for GetWindowListWithTagsReply {
    type Request = GetWindowListWithTags;

    fn encode(&self) -> Vec<u8> {
        let count = (self.windows.len() as u32).to_le_bytes();
        let mut body = ndr_bytes();
        body.extend(ReturnCode::SUCCESS.0.to_le_bytes());
        body.extend(count);
        body.extend(self.windows.iter().flat_map(|wid| wid.0.to_le_bytes()));
        body.extend(count);
        MessageBuilder::reply_to(GetWindowListWithTags::ID)
            .body(&body)
            .build()
    }
}

/// `RegisterColorSpace` (29853, session port): make the server know a serialized color space and name it (8 samples, one
/// payload: the 3834-byte binary plist of an ICC profile, the same bytes [`recorded_color_space`] has for `0x7ba06ee3`).
/// Complex, 56 bytes: one out-of-line descriptor, the NDR record and the byte count, which must be the descriptor's size.
/// Reply: [`WordsReply`] of one word, the identifier, which `CopyColorSpace` then takes from any client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisterColorSpace {
    /// The color space, as the property list the client serialized it into.
    pub plist: Vec<u8>,
}

impl RequestMessage for RegisterColorSpace {
    const ID: MessageId = MessageId(29853);

    /// Anything but one out-of-line region of the body's count of bytes is `MIG_TYPE_ERROR`.
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let [Descriptor::Ool { .. }] = message.descriptors[..] else {
            return Err(MigError::TypeError);
        };
        let [count] = crate::window::plain_words::<1>(message)?;
        let plist = message
            .region(0)
            .filter(|bytes| bytes.len() == count as usize)
            .ok_or(MigError::TypeError)?;
        Ok(Self {
            plist: plist.to_vec(),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut body = ndr_bytes();
        body.extend((self.plist.len() as u32).to_le_bytes());
        MessageBuilder::request(Self::ID)
            .region(&self.plist)
            .body(&body)
            .build()
    }
}

bare_request! {
    /// `GetKeyFocusProcess` (29339): which process has the keyboard (45 samples). Reply: [`WordsReply`] of three words,
    /// the process serial number (high, low) and a one-byte boolean flag that is 1 in 41 of 45 replies and 0 in 4.
    GetKeyFocusProcess = 29339
}
bare_request! {
    /// `EnsureSpaceSwitchToActiveProcess` (29650): 24 bytes, no reply port (8 samples). Not understood beyond the name.
    EnsureSpaceSwitchToActiveProcess = 29650
}
bare_request! {
    /// `DequeueHideOrShowServiceReq` (29448): take the next show or hide request for this process (10 samples). Reply:
    /// [`WordsReply`] of four words: the operation (3 in 6 replies, 2 in 4; it is not the request's own operation word, which is 7
    /// where this one is 3), the request id, and the process serial number.
    DequeueHideOrShowServiceReq = 29448
}
name_request! {
    /// `IsCursorRegistered` (29329): whether a cursor name is registered (24 samples: `com.apple.coregraphics.Arrow`
    /// true in 16 and `com.apple.coregraphics.IBeam` in 4; `com.apple.cursor.34` false in 3 and true in 1). Reply: [`BoolReply`].
    IsCursorRegistered = 29329
}
name_request! {
    /// `SetRegisteredCursor` (29328): make a registered cursor the current one (70 samples, no reply port).
    SetRegisteredCursor = 29328
}
/// `GetConnectionProperty` (29382): a connection property by name (11 samples, `ConnectionDefaultSpace`). Request: the
/// connection id (the sender's own in 3 of 3) and the key. Reply: [`ArrayReply`] of the value as a binary plist, empty
/// (not set) in 3 of 3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetConnectionProperty {
    /// The connection.
    pub cid: sugarplum_models::ConnectionId,
    /// The key.
    pub name: String,
}

impl RequestMessage for GetConnectionProperty {
    const ID: MessageId = MessageId(29382);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let cid = sugarplum_models::ConnectionId(crate::window::plain_words::<1>(message)?[0]);
        Ok(Self {
            cid,
            name: key_at(message.body, 12)?.0,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut body = ndr_bytes();
        body.extend(self.cid.0.to_le_bytes());
        body.extend(inline_string(&self.name));
        MessageBuilder::request(Self::ID).body(&body).build()
    }
}

/// `SetConnectionProperty` (29381): set a connection property (9 samples: `suspendResume`, `SetsCursorInBackground`).
/// The same layout as `SetWindowProperty` without the window: the key as an inline string, then the byte count of the value,
/// a one-object binary plist, out of line. No reply port in any of its 38 recorded requests: it is never answered. The plist is kept as sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetConnectionProperty {
    /// The connection: the sender's own id in 9 of 9.
    pub cid: sugarplum_models::ConnectionId,
    /// The key.
    pub key: String,
    /// The value, as the plist bytes.
    pub plist: Vec<u8>,
}

impl RequestMessage for SetConnectionProperty {
    const ID: MessageId = MessageId(29381);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let cid = sugarplum_models::ConnectionId(crate::window::plain_words::<1>(message)?[0]);
        let (key, at) = key_at(message.body, 12)?;
        let count = message.body.get(at..at + 4).ok_or(MigError::BadArguments)?;
        let count = u32::from_le_bytes([count[0], count[1], count[2], count[3]]) as usize;
        let plist = message
            .region(0)
            .filter(|bytes| bytes.len() == count)
            .ok_or(MigError::BadArguments)?;
        Ok(Self {
            cid,
            key,
            plist: plist.to_vec(),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut body = ndr_bytes();
        body.extend(self.cid.0.to_le_bytes());
        body.extend(inline_string(&self.key));
        body.extend((self.plist.len() as u32).to_le_bytes());
        MessageBuilder::request(Self::ID)
            .region(&self.plist)
            .body(&body)
            .build()
    }
}

bare_request! {
    /// `GetPortStreamOutofline` (29317): fetch the connection's queued events (444 recorded calls, 209 with nothing to
    /// deliver), which WindowServer announced with a bare wakeup message on the connection's event port. Reply:
    /// [`ArrayReply`] whose out-of-line bytes are a stream of records, events and connection notifications, in
    /// [`crate::event_stream`]'s format (1 to 10 records per non-empty reply, at most 1720 bytes in `-3`). An
    /// empty stream is the answer for "nothing queued".
    GetPortStreamOutofline = 29317
}
words_request! {
    /// `GetRealtimeDisplayDataShmemPort` (29703, connection port): a memory entry with the realtime display data (1235
    /// samples). One word, `0x5b81c5c0` in all of them: the display id, which
    /// [`SetMenuBars`](crate::menu_bar::SetMenuBars) carries too. Reply: a port (`COPY_SEND`). The client maps
    /// 0x40 bytes of the page read-only ([`crate::shmem::Page::access`]); their contents are not known.
    GetRealtimeDisplayDataShmemPort = 29703 { display: sugarplum_models::DisplayId }
}
words_request! {
    /// `DisplayGetRefreshTiming` (30023): the display's refresh timing (1235 samples, always right after the call
    /// above, with the same word). Reply: [`WordsReply`] of four words, `0 0 0x01fca055 0` in 56 of 56: a recorded
    /// constant, probably a refresh interval in nanoseconds (33.33 ms, 30 Hz, on the reference VM, which has no GPU).
    DisplayGetRefreshTiming = 30023 { display: sugarplum_models::DisplayId }
}
words_request! {
    /// `ReserveStructuralRegionIDRange` (29645): reserve a range of structural region ids (12 samples, 1000 = `0x3e8`).
    /// Reply: [`WordsReply`] of two words, the first id as a `u64` (`0xfb3` in the sample).
    ReserveStructuralRegionIDRange = 29645 { count: u32, zero: u32 }
}
words_request! {
    /// `StructuralRegionSetEventMask` (29598, 1089 samples, no reply port): a structural region's event mask, the region's
    /// `u64` id (low, high) and a 32-bit mask (`0x04400034` in the sample).
    StructuralRegionSetEventMask = 29598 { id: sugarplum_models::StructuralRegionId, mask: EventMask }
}
words_request! {
    /// `StructuralRegionSetClippedByWindow` (29599, 169 samples, no reply port): the region's id and a word that is 0 in
    /// every sample (presumably a window id, 0 for none).
    StructuralRegionSetClippedByWindow = 29599 { id: sugarplum_models::StructuralRegionId, window: sugarplum_models::WindowId }
}
words_request! {
    /// `RemoveStructuralRegion` (29594, 1110 samples, no reply port): the region's id.
    RemoveStructuralRegion = 29594 { id: sugarplum_models::StructuralRegionId }
}
words_request! {
    /// `TrackingRegionSetIsEnabled` (29601, 1270 samples, no reply port): the region's id and an enable flag (1 in 750 of the
    /// 1270 requests, 0 in 520).
    TrackingRegionSetIsEnabled = 29601 { id: sugarplum_models::StructuralRegionId, enabled: bool }
}

/// `AddStructuralRegionOfType` (29593, 1194 samples, no reply port): add a structural region (a hit-test or tracking area)
/// to a window, with its shape out of line. Body: a kind (1 in the samples), the window, three words that are not decoded
/// (the third is nonzero in some requests of the open-and-save panel service, which also names window 0), the region's byte
/// count, a word that is 0 in the samples, and the region's id (`u64`, from [`ReserveStructuralRegionIDRange`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddStructuralRegionOfType {
    /// The region type: 1 in the samples.
    pub kind: u32,
    /// The window it belongs to.
    pub wid: WindowId,
    /// The shape in window coordinates: the recorded shapes include the title bar's buttons at 7 6 to 61 22 and boxes starting
    /// at -4, and extend to 330 in a window whose frame was 326 wide at x=171, so they are not desktop coordinates.
    pub shape: crate::region::Region<WindowLocal>,
    /// The three words after the window, carried and sent back unchanged.
    pub undecoded: UndecodedWords<3>,
    /// The word after the byte count, 0 in the samples.
    pub after_count: u32,
    /// The id.
    pub id: sugarplum_models::StructuralRegionId,
}

/// Words of a request that are not understood: kept as sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UndecodedWords<const N: usize>(pub [u32; N]);

impl RequestMessage for AddStructuralRegionOfType {
    const ID: MessageId = MessageId(29593);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let words = crate::window::plain_words::<9>(message)?;
        let bytes = message
            .region(0)
            .filter(|bytes| bytes.len() == words[5] as usize)
            .ok_or(MigError::BadArguments)?;
        Ok(Self {
            kind: words[0],
            wid: WindowId(words[1]),
            shape: crate::region::Region::decode(bytes).map_err(|_| MigError::BadArguments)?,
            undecoded: UndecodedWords([words[2], words[3], words[4]]),
            after_count: words[6],
            id: sugarplum_models::StructuralRegionId(
                u64::from(words[7]) | (u64::from(words[8]) << 32),
            ),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let region = self.shape.encode();
        let words = [
            self.kind,
            self.wid.0,
            self.undecoded.0[0],
            self.undecoded.0[1],
            self.undecoded.0[2],
            region.len() as u32,
            self.after_count,
            self.id.0 as u32,
            (self.id.0 >> 32) as u32,
        ];
        let mut body = ndr_bytes();
        body.extend(words.iter().flat_map(|word| word.to_le_bytes()));
        MessageBuilder::request(Self::ID)
            .region(&region)
            .body(&body)
            .build()
    }
}

/// `StructuralRegionSetShape` (29595, 89 samples, no reply port): replace a structural region's shape. Body: the id (`u64`)
/// and the region's byte count; the region is out of line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralRegionSetShape {
    /// The id.
    pub id: sugarplum_models::StructuralRegionId,
    /// The new shape, in window coordinates.
    pub shape: crate::region::Region<WindowLocal>,
}

impl RequestMessage for StructuralRegionSetShape {
    const ID: MessageId = MessageId(29595);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let words = crate::window::plain_words::<3>(message)?;
        let bytes = message
            .region(0)
            .filter(|bytes| bytes.len() == words[2] as usize)
            .ok_or(MigError::BadArguments)?;
        Ok(Self {
            id: sugarplum_models::StructuralRegionId(
                u64::from(words[0]) | (u64::from(words[1]) << 32),
            ),
            shape: crate::region::Region::decode(bytes).map_err(|_| MigError::BadArguments)?,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let region = self.shape.encode();
        let words = [
            self.id.0 as u32,
            (self.id.0 >> 32) as u32,
            region.len() as u32,
        ];
        let mut body = ndr_bytes();
        body.extend(words.iter().flat_map(|word| word.to_le_bytes()));
        MessageBuilder::request(Self::ID)
            .region(&region)
            .body(&body)
            .build()
    }
}

/// `SetKeyTranslationTable` (29426, 17 samples, no reply port): the keyboard's translation table, out of line: 5032 bytes
/// in all 17 requests (`02 10 00 01 ec 00 00 00 08 ...`, the `uchr` data `UCKeyTranslate` reads, in the first 4096 bytes
/// the dump keeps). Body: the byte count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetKeyTranslationTable {
    /// The table as sent.
    pub table: Vec<u8>,
}

impl RequestMessage for SetKeyTranslationTable {
    const ID: MessageId = MessageId(29426);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let count = crate::window::plain_words::<1>(message)?[0] as usize;
        let table = message
            .region(0)
            .filter(|bytes| bytes.len() == count)
            .ok_or(MigError::BadArguments)?;
        Ok(Self {
            table: table.to_vec(),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut body = ndr_bytes();
        body.extend((self.table.len() as u32).to_le_bytes());
        MessageBuilder::request(Self::ID)
            .region(&self.table)
            .body(&body)
            .build()
    }
}

/// `SetBackgroundEventMaskAndShape` (29253, 88 samples, no reply port): the events this connection wants from the whole
/// screen (`SLSSetBackgroundEventMask`), with a shape out of line: none (no bytes) in 54 samples and a region in 34. Body: the
/// mask, the shape's byte count and a word that is 1 in 54 requests, every one with a shape among them, and 0 in 34 (not
/// understood).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetBackgroundEventMaskAndShape {
    /// The events it wants. An empty mask clears them.
    pub mask: EventMask,
    /// The shape. The recorded ones are the whole 1280x800 display, its left and right edges, and part of its top edge, one
    /// point wide: desktop points by the look of it, but with one display at the origin nothing rules out another unit.
    pub shape: crate::region::Region<crate::region::Unestablished>,
    /// The word after the byte count, carried as sent.
    pub undecoded: UndecodedWords<1>,
}

impl RequestMessage for SetBackgroundEventMaskAndShape {
    const ID: MessageId = MessageId(29253);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let words = crate::window::plain_words::<3>(message)?;
        let bytes = message
            .region(0)
            .filter(|bytes| bytes.len() == words[1] as usize)
            .ok_or(MigError::BadArguments)?;
        // No shape is no bytes at all in the samples; a shape that is sent is a region.
        let shape = if bytes.is_empty() {
            crate::region::Region::default()
        } else {
            crate::region::Region::decode(bytes).map_err(|_| MigError::BadArguments)?
        };
        Ok(Self {
            mask: EventMask::from_bits_retain(words[0]),
            shape,
            undecoded: UndecodedWords([words[2]]),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let shape = if self.shape.is_empty() {
            Vec::new()
        } else {
            self.shape.encode()
        };
        let mut body = ndr_bytes();
        body.extend(
            [self.mask.bits(), shape.len() as u32, self.undecoded.0[0]]
                .iter()
                .flat_map(|word| word.to_le_bytes()),
        );
        MessageBuilder::request(Self::ID)
            .region(&shape)
            .body(&body)
            .build()
    }
}

words_request! {
    /// `CopySpaces` (29524): the Space ids a mask selects (50 samples, mask `0x80007`).
    /// Reply: [`ArrayReply`] of `u64` ids, whose count is the number of ids: the one Space `1` on the reference VM.
    CopySpaces = 29524 { mask: SpaceMask }
}

/// `CopySpacesForWindows` (29525): the Spaces that hold windows (42 samples). Request (complex, one out-of-line array of
/// `u32` window ids): a mask (`0x10007` and `0x40007` in the samples) and the number of windows (1, equal to the array's
/// size over four, else `MIG_BAD_ARGUMENTS`). Reply: [`ArrayReply`] of `u64` Space ids, whose count is the
/// number of ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopySpacesForWindows {
    /// Which Spaces to report.
    pub mask: SpaceMask,
    /// The windows.
    pub windows: Vec<WindowId>,
}

impl RequestMessage for CopySpacesForWindows {
    const ID: MessageId = MessageId(29525);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let words = crate::window::plain_words::<2>(message)?;
        let count = words[1] as usize;
        let bytes = message
            .region(0)
            .filter(|bytes| Some(bytes.len()) == count.checked_mul(4))
            .ok_or(MigError::BadArguments)?;
        let windows = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| WindowId(u32::from_le_bytes(*chunk)))
            .collect();
        Ok(Self {
            mask: SpaceMask(words[0]),
            windows,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let bytes: Vec<u8> = self
            .windows
            .iter()
            .flat_map(|window| window.0.to_le_bytes())
            .collect();
        let mut body = ndr_bytes();
        body.extend(
            [self.mask.0, self.windows.len() as u32]
                .iter()
                .flat_map(|word| word.to_le_bytes()),
        );
        MessageBuilder::request(Self::ID)
            .region(&bytes)
            .body(&body)
            .build()
    }
}

words_request! {
    /// `CopySessionClientDictionary` (29016, service port): the session's description for a client (20 samples). Three words:
    /// the client's audit session id, its user id and a 0 that is not understood: (100006, 501, 0) in all 20 requests. Reply: [`ArrayReply`] of a binary plist, see [`session_dictionary`].
    CopySessionClientDictionary = 29016 { audit_session: u32, uid: u32, zero: u32 }
}

/// The user the server runs as, which the session dictionary names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionUser {
    /// The primary group id.
    pub gid: u32,
    /// The login name.
    pub short_name: String,
    /// The full name, or empty.
    pub long_name: String,
}

/// The reply plist of [`CopySessionClientDictionary`]: a dictionary with the keys and types of the recording, in the order the recorded file stores them (a dictionary has
/// no order a reader may rely on). The
/// values are the server's: the console is ours, the session id is [`SessionId::CONSOLE`], the security session and audit
/// ids and the user id are the request's, the group and names are `user`'s (the long name falls back to the short one),
/// login is done, and neither safe boot nor safe login is on.
#[must_use]
pub fn session_dictionary(request: &CopySessionClientDictionary, user: &SessionUser) -> Vec<u8> {
    use crate::plist::{Dictionary, Value, write};
    let long_name = if user.long_name.is_empty() {
        &user.short_name
    } else {
        &user.long_name
    };
    let entries: Dictionary = [
        ("kCGSSessionOnConsoleKey", Value::from(true)),
        ("kCGSSessionIDKey", Value::from(SessionId::CONSOLE.0)),
        ("kSCSecuritySessionID", Value::from(request.audit_session)),
        ("kCGSSessionAuditIDKey", Value::from(request.audit_session)),
        ("kCGSSessionUserIDKey", Value::from(request.uid)),
        ("kCGSSessionGroupIDKey", Value::from(user.gid)),
        (
            "kCGSSessionUserNameKey",
            Value::from(user.short_name.as_str()),
        ),
        // This key and the next really are spelled `kCGSession...`, without the second S.
        ("kCGSessionLongUserNameKey", Value::from(long_name.as_str())),
        ("kCGSessionLoginDoneKey", Value::from(true)),
        ("kCGSSessionSystemSafeBoot", Value::from(false)),
        ("kCGSSessionLoginwindowSafeLogin", Value::from(false)),
    ]
    .into_iter()
    .collect();
    write(&Value::from(entries))
}

/// The recorded `CopyColorSpace` replies: the plist of `0x7ba06ee3` (3834 bytes) and of `0xdf7d28d9` (61 bytes), from
/// the Big Sur reference VM. Recorded constants; the identifiers are `CGColorSpaceGetIdentifier` values.
#[must_use]
pub const fn recorded_color_space(id: ColorSpaceId) -> Option<&'static [u8]> {
    match id.0 {
        0x7ba0_6ee3 => Some(include_bytes!("recorded/color-space-7ba06ee3.plist")),
        0xdf7d_28d9 => Some(include_bytes!("recorded/color-space-df7d28d9.plist")),
        _ => None,
    }
}

/// The color space identifiers of the recording, in the order of the table above.
pub const RECORDED_COLOR_SPACES: [ColorSpaceId; 2] =
    [ColorSpaceId(0x7ba0_6ee3), ColorSpaceId(0xdf7d_28d9)];

/// A decoded connection-level call.
#[derive(Clone, Debug, PartialEq)]
pub enum ConnectionCall {
    /// [`GetOnScreenWindowCount`].
    OnScreenCount(GetOnScreenWindowCount),
    /// [`GetWindowListWithTags`].
    WindowList(GetWindowListWithTags),
    /// [`GetSymbolicHotKeyRepresentation`].
    HotKeyRepresentation(GetSymbolicHotKeyRepresentation),
    /// [`IsSymbolicHotKeyEnabled`].
    HotKeyEnabled(IsSymbolicHotKeyEnabled),
    /// [`RegisterColorSpace`].
    RegisterColorSpace(RegisterColorSpace),
    /// [`CoalesceEventsInMask`].
    Coalesce(CoalesceEventsInMask),
    /// [`DisableUpdateForConnection`].
    DisableUpdate(DisableUpdateForConnection),
    /// [`ReenableUpdateForConnectionSync`].
    ReenableUpdate(ReenableUpdateForConnectionSync),
    /// [`SetSymbolicHotKeyWithOption`].
    HotKey(SetSymbolicHotKeyWithOption),
    /// [`DisplayChangedSeedCheckValidity`].
    SeedValid(DisplayChangedSeedCheckValidity),
    /// [`CompleteServiceReq`].
    CompleteService(CompleteServiceReq),
    /// [`AppShowHideOp`].
    ShowHide(AppShowHideOp),
    /// [`CopyColorSpace`].
    ColorSpace(CopyColorSpace),
    /// [`GetKeyFocusProcess`].
    KeyFocus(GetKeyFocusProcess),
    /// [`EnsureSpaceSwitchToActiveProcess`].
    EnsureSpace(EnsureSpaceSwitchToActiveProcess),
    /// [`DequeueHideOrShowServiceReq`].
    Dequeue(DequeueHideOrShowServiceReq),
    /// [`IsCursorRegistered`].
    CursorRegistered(IsCursorRegistered),
    /// [`SetRegisteredCursor`].
    SetCursor(SetRegisteredCursor),
    /// [`GetConnectionProperty`].
    GetProperty(GetConnectionProperty),
    /// [`SetConnectionProperty`].
    SetProperty(SetConnectionProperty),
    /// [`GetPortStreamOutofline`].
    EventStream(GetPortStreamOutofline),
    /// [`GetRealtimeDisplayDataShmemPort`].
    DisplayDataPort(GetRealtimeDisplayDataShmemPort),
    /// [`DisplayGetRefreshTiming`].
    RefreshTiming(DisplayGetRefreshTiming),
    /// [`ReserveStructuralRegionIDRange`].
    ReserveRegions(ReserveStructuralRegionIDRange),
    /// [`AddStructuralRegionOfType`].
    AddRegion(AddStructuralRegionOfType),
    /// [`StructuralRegionSetEventMask`].
    RegionEventMask(StructuralRegionSetEventMask),
    /// [`StructuralRegionSetClippedByWindow`].
    RegionClipped(StructuralRegionSetClippedByWindow),
    /// [`StructuralRegionSetShape`].
    RegionShape(StructuralRegionSetShape),
    /// [`RemoveStructuralRegion`].
    RemoveRegion(RemoveStructuralRegion),
    /// [`TrackingRegionSetIsEnabled`].
    TrackingEnabled(TrackingRegionSetIsEnabled),
    /// [`SetKeyTranslationTable`].
    KeyTable(SetKeyTranslationTable),
    /// [`SetBackgroundEventMaskAndShape`].
    BackgroundMask(SetBackgroundEventMaskAndShape),
    /// [`CopySpaces`].
    Spaces(CopySpaces),
    /// [`CopySpacesForWindows`].
    SpacesForWindows(CopySpacesForWindows),
    /// [`CopySessionClientDictionary`].
    SessionDictionary(CopySessionClientDictionary),
}

impl ConnectionCall {
    /// Decode a request that passed the generic check, or `None` if `id` is not one of these.
    ///
    /// # Errors
    ///
    /// Returns the error the stub would reply when the arguments are wrong.
    pub fn decode(id: MessageId, message: &Message<'_>) -> Option<Result<Self, MigError>> {
        macro_rules! pick {
            ($($ty:ident => $variant:ident),* $(,)?) => {
                match id {
                    $($ty::ID => Some($ty::decode(message).map(Self::$variant)),)*
                    _ => None,
                }
            };
        }
        pick! {
            GetOnScreenWindowCount => OnScreenCount,
            GetWindowListWithTags => WindowList,
            GetSymbolicHotKeyRepresentation => HotKeyRepresentation,
            IsSymbolicHotKeyEnabled => HotKeyEnabled,
            RegisterColorSpace => RegisterColorSpace,
            CoalesceEventsInMask => Coalesce,
            DisableUpdateForConnection => DisableUpdate,
            ReenableUpdateForConnectionSync => ReenableUpdate,
            SetSymbolicHotKeyWithOption => HotKey,
            DisplayChangedSeedCheckValidity => SeedValid,
            CompleteServiceReq => CompleteService,
            AppShowHideOp => ShowHide,
            CopyColorSpace => ColorSpace,
            GetKeyFocusProcess => KeyFocus,
            EnsureSpaceSwitchToActiveProcess => EnsureSpace,
            DequeueHideOrShowServiceReq => Dequeue,
            IsCursorRegistered => CursorRegistered,
            SetRegisteredCursor => SetCursor,
            GetConnectionProperty => GetProperty,
            SetConnectionProperty => SetProperty,
            GetPortStreamOutofline => EventStream,
            GetRealtimeDisplayDataShmemPort => DisplayDataPort,
            DisplayGetRefreshTiming => RefreshTiming,
            ReserveStructuralRegionIDRange => ReserveRegions,
            AddStructuralRegionOfType => AddRegion,
            StructuralRegionSetEventMask => RegionEventMask,
            StructuralRegionSetClippedByWindow => RegionClipped,
            StructuralRegionSetShape => RegionShape,
            RemoveStructuralRegion => RemoveRegion,
            TrackingRegionSetIsEnabled => TrackingEnabled,
            SetKeyTranslationTable => KeyTable,
            SetBackgroundEventMaskAndShape => BackgroundMask,
            CopySpaces => Spaces,
            CopySpacesForWindows => SpacesForWindows,
            CopySessionClientDictionary => SessionDictionary,
        }
    }
}

impl ConnectionCall {
    /// The request as the relay forwards it.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::OnScreenCount(r) => r.encode(),
            Self::WindowList(r) => r.encode(),
            Self::HotKeyRepresentation(r) => r.encode(),
            Self::HotKeyEnabled(r) => r.encode(),
            Self::RegisterColorSpace(r) => r.encode(),
            Self::Coalesce(r) => r.encode(),
            Self::DisableUpdate(r) => r.encode(),
            Self::ReenableUpdate(r) => r.encode(),
            Self::HotKey(r) => r.encode(),
            Self::SeedValid(r) => r.encode(),
            Self::CompleteService(r) => r.encode(),
            Self::ShowHide(r) => r.encode(),
            Self::ColorSpace(r) => r.encode(),
            Self::KeyFocus(r) => r.encode(),
            Self::EnsureSpace(r) => r.encode(),
            Self::Dequeue(r) => r.encode(),
            Self::CursorRegistered(r) => r.encode(),
            Self::SetCursor(r) => r.encode(),
            Self::GetProperty(r) => r.encode(),
            Self::SetProperty(r) => r.encode(),
            Self::EventStream(r) => r.encode(),
            Self::DisplayDataPort(r) => r.encode(),
            Self::RefreshTiming(r) => r.encode(),
            Self::ReserveRegions(r) => r.encode(),
            Self::AddRegion(r) => r.encode(),
            Self::RegionEventMask(r) => r.encode(),
            Self::RegionClipped(r) => r.encode(),
            Self::RegionShape(r) => r.encode(),
            Self::RemoveRegion(r) => r.encode(),
            Self::TrackingEnabled(r) => r.encode(),
            Self::KeyTable(r) => r.encode(),
            Self::BackgroundMask(r) => r.encode(),
            Self::Spaces(r) => r.encode(),
            Self::SpacesForWindows(r) => r.encode(),
            Self::SessionDictionary(r) => r.encode(),
        }
    }
}

/// The reply to [`GetRealtimeDisplayDataShmemPort`]: complex with one port (`COPY_SEND`) and no body, 40 bytes.
#[must_use]
pub fn display_data_port_reply(port: PortHandle) -> Vec<u8> {
    MessageBuilder::reply_to(GetRealtimeDisplayDataShmemPort::ID)
        .port(port, Disposition::CopySend)
        .build()
}

/// The reply to [`GetKeyFocusProcess`] and [`DequeueHideOrShowServiceReq`] and the like, built from a process serial number.
#[must_use]
pub fn key_focus_reply(psn: ProcessSerialNumber, has_focus: bool) -> Vec<u8> {
    ReplyMessage::encode(&WordsReply::<GetKeyFocusProcess, 3>::new([
        psn.high,
        psn.low,
        u32::from(has_focus),
    ]))
}

/// A boolean reply for the request `R`.
#[must_use]
pub fn bool_reply<R: RequestMessage>(value: bool) -> Vec<u8> {
    ReplyMessage::encode(&BoolReply::<R>::new(value))
}

/// An array reply for the request `R`.
#[must_use]
pub fn array_reply<R: ArrayRoutine>(bytes: Vec<u8>) -> Vec<u8> {
    ReplyMessage::encode(&ArrayReply::<R>::new(bytes))
}

// The count is the number of `u64` ids: 1 for 8 bytes in 50 of 50 replies.
impl ArrayRoutine for CopySpaces {
    const BYTES_PER_COUNT: usize = size_of::<u64>();
}
// The count is the number of `u64` ids: 1 for 8 bytes in 38 of 42 replies, 0 for none in 4.
impl ArrayRoutine for CopySpacesForWindows {
    const BYTES_PER_COUNT: usize = size_of::<u64>();
}
// The count is the byte length: 3834 in 34 replies, 61 in 16.
impl ArrayRoutine for CopyColorSpace {
    const BYTES_PER_COUNT: usize = 1;
}
// The count is the byte length: 427 in 20 of 20 replies.
impl ArrayRoutine for CopySessionClientDictionary {
    const BYTES_PER_COUNT: usize = 1;
}
// The count is the byte length in all 1777 replies, 936 of them not empty.
impl ArrayRoutine for GetPortStreamOutofline {
    const BYTES_PER_COUNT: usize = 1;
}
// 0 for an empty array in 11 of 11 replies, which does not show the unit. Bytes, as for the other property lists.
impl ArrayRoutine for GetConnectionProperty {
    const BYTES_PER_COUNT: usize = 1;
}

impl crate::window::WordsRoutine for GetOnScreenWindowCount {
    const REPLY_WORDS: usize = 1;
}
impl crate::window::WordsRoutine for GetSymbolicHotKeyRepresentation {
    const REPLY_WORDS: usize = 13;
}
impl crate::window::WordsRoutine for IsSymbolicHotKeyEnabled {
    const REPLY_WORDS: usize = 1;
}
impl crate::window::WordsRoutine for RegisterColorSpace {
    const REPLY_WORDS: usize = 1;
}
impl crate::window::WordsRoutine for GetKeyFocusProcess {
    const REPLY_WORDS: usize = 3;
}
impl crate::window::WordsRoutine for DequeueHideOrShowServiceReq {
    const REPLY_WORDS: usize = 4;
}
impl crate::window::WordsRoutine for DisplayGetRefreshTiming {
    const REPLY_WORDS: usize = 4;
}
impl crate::window::WordsRoutine for ReserveStructuralRegionIDRange {
    const REPLY_WORDS: usize = 2;
}
