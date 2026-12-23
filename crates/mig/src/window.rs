//! The window routines of Big Sur's WindowServer: creating, shaping and describing windows.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired-2` and `-3`, decoded with
//! `harness/macos-probe/mig-samples.py`) and the disassembly of the server stubs in SkyLight 20G1443. A plain
//! window request is NDR, the window id and some words; its reply is a status and some words. Regions travel out
//! of line in the format of [`crate::region`]. Every type says which fields are understood and how that is known,
//! and which are recorded constants with their sample counts.

use sugarplum_models::{
    BackingType, ColorSpaceId, ConnectionId, Desktop, DesktopPoint, DesktopRect,
    DisplayChangedSeed, EventMask, HostTime, MessageId, OrderMode, PixelScale, PortHandle,
    ProcessSerialNumber, ReturnCode, WindowId, WindowLevel, WindowLocal, WindowPoint, WindowTags,
};
use zerocopy::little_endian::{I32, U32};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use crate::body::{BodyReader, Codec, Field, InlineRegion, List, Name, OutOfLine};
use crate::macros::{calls, request};
use crate::menu_bar::SetMenuBars;
use crate::message::{Disposition, Message, MessageBuilder, MigError, NdrRecord};
use crate::region::{Region, Unestablished};
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::{ArrayRoutine, StatusReply};
use crate::transaction::TransactionCommitAsync;

/// A routine whose reply is a status and a fixed number of words: the number is stated once, here, and [`WordsReply`] of
/// the wrong length for the routine does not compile.
pub trait WordsRoutine: RequestMessage {
    /// How many words follow the status in the reply.
    const REPLY_WORDS: usize;
}

macro_rules! words_routines {
    ($($routine:ty = $words:literal),* $(,)?) => {
        $(impl WordsRoutine for $routine {
            const REPLY_WORDS: usize = $words;
        })*
    };
}

/// A reply that is a status and `N` words, for the request `R`, where `N` is the routine's own
/// ([`WordsRoutine::REPLY_WORDS`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordsReply<R: WordsRoutine, const N: usize> {
    /// The words after the status.
    pub words: [u32; N],
    request: std::marker::PhantomData<R>,
}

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

request! {
    /// `DoDeferredOrdering` (29368): `SLSDoDeferredOrdering(cid, wid, force, activate, time, event number, activation number)`,
    /// with which the app finishes a click whose ordering the server left to it. 68 bytes and no reply port in any of the 29
    /// samples: the client does not wait and the server never answers. The words are the process serial number (high, low),
    /// `force`, `activate` (both tested against 0 as whole words by the stub), the window, the event's time (unaligned at 52),
    /// its event number and its activation number. In all 29 samples `force` and the event number are 0 (the probe posts
    /// events without numbers), and the activation number is 0 where `activate` is 0 and otherwise counts up (`0xa` to
    /// `0x16`).
    #[derive(Copy)]
    DoDeferredOrdering = 29368 {
        /// The process serial number.
        psn: ProcessSerialNumber,
        /// `force`: the stub only tests it against 0. 0 in every sample.
        force: u32,
        /// `activate`: the stub only tests it against 0.
        activate: u32,
        /// The window.
        wid: WindowId,
        /// The event's time.
        event_time: HostTime,
        /// The event's number, 0 in every sample.
        event_number: i32,
        /// The event's activation number: 0 where `activate` is 0.
        activation_number: u32,
    }
}

request! {
    /// `TerminateWindow` (29205): release a window (`SLSReleaseWindow`, 24 samples, no reply port). The status is 0 for a
    /// window that does not exist or that the sender may not release, and nothing happens then.
    #[derive(Copy, Eq)]
    TerminateWindow = 29205 {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `OrderWindow` (29210): put a window above or below another, or take it off the screen (`SLSOrderWindow`; 5 samples in
    /// the recording of Calculator's menu, `goal27-mig-menu3`, all of a menu being taken off). Reply: a status, 1000 for a
    /// window that does not exist or that the sender may not order.
    #[derive(Copy, Eq)]
    OrderWindow = 29210 {
        /// The window.
        wid: WindowId,
        /// Where to put it.
        mode: OrderMode,
        /// The window to place it against, or [`WindowId::NONE`].
        relative: WindowId,
    }
}

request! {
    /// `BlockWindowOrdering` (29367, 2 samples in `goal27-mig-menu3`, both 0): hold back the ordering that a click left
    /// pending, if the request is newer than what the server has done. Reply: [`WordsReply`] of one word, 1 if it was held
    /// back and 0 if not (0 in both).
    #[derive(Copy, Eq)]
    BlockWindowOrdering = 29367 {
        /// The number the server compares with a counter of the session's.
        number: i32,
    }
}

request! {
    /// `SetMouseFocusWindow` (29288, 12 samples, no reply port): name the window that has the mouse, which
    /// Calculator does with its menu window when a menu opens. What the server uses it for is not understood.
    #[derive(Copy, Eq)]
    SetMouseFocusWindow = 29288 {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `FindWindow` (29214): the front window under a point (`SLSFindWindowAndOwner`, 7 samples). Reply: [`FindWindowReply`].
    #[derive(Copy, Eq)]
    FindWindow = 29214 {
        /// Where to start, with [`relation`](Self::relation), or [`WindowId::NONE`] for the front, as in every sample.
        start: WindowId,
        /// [`OrderPlace::Below`](sugarplum_models::OrderPlace::Below) to leave out [`start`](Self::start) and the windows in
        /// front of it, or anything else to start at it. 1 in every sample.
        relation: OrderMode,
        /// The point.
        point: DesktopPoint,
        /// Not understood: 0 in every sample. The server passes it to the test of each window.
        flag_a: bool,
        /// Not understood: 0 in every sample. The server passes it to the test of each window.
        flag_b: bool,
    }
}

/// A window under a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoundWindow {
    /// The window.
    pub wid: WindowId,
    /// The connection that owns it, or 0.
    pub owner: ConnectionId,
    /// The point in the window's coordinates.
    pub point: WindowPoint,
}

/// The reply to [`FindWindow`], 52 bytes: a status of 0, the point, the window and its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FindWindowReply(
    /// The window, or `None` for none: window 0 of connection 0, with the least `i32` for both coordinates.
    pub Option<FoundWindow>,
);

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

request! {
    /// `WindowRoutingRecordsForScreenLocation` (29604): who gets an event at a point (45 samples). Reply:
    /// [`ArrayReply`](crate::session::ArrayReply) of a property list, see [`routing_records`], or status 1000 if there is no window at the point.
    #[derive(Copy, Eq)]
    WindowRoutingRecordsForScreenLocation = 29604 {
        /// The point.
        point: DesktopPoint,
    }
}

// The count is the byte length: 165 in the recorded replies.
impl ArrayRoutine for WindowRoutingRecordsForScreenLocation {
    const BYTES_PER_COUNT: usize = 1;
}

/// The reply plist of [`WindowRoutingRecordsForScreenLocation`]: the window and one record of who gets the event, its owner
/// with the point in the window's coordinates. The server puts more records before that one for the parts of a window that
/// another process draws, which no recording has; `Context ID` is 0 for the owner's.
#[must_use]
pub fn routing_records(found: &FoundWindow) -> Vec<u8> {
    use crate::plist::{Dictionary, Value, write};
    let dictionary = |entries: Vec<(&str, Value)>| -> Value {
        Value::from(entries.into_iter().collect::<Dictionary>())
    };
    let location = dictionary(vec![
        ("X", Value::from(f64::from(found.point.x))),
        ("Y", Value::from(f64::from(found.point.y))),
    ]);
    let owner = dictionary(vec![
        ("Location", location),
        ("Context ID", Value::from(0_u32)),
        ("Connection ID", Value::from(found.owner.0)),
    ]);
    write(&dictionary(vec![
        ("Routing Records", Value::from(vec![owner])),
        ("WindowID", Value::from(found.wid.0)),
    ]))
}

request! {
    /// `SetWindowLevel` (29212): set a window's level. Request: the window and the level (24 in all 8 requests;
    /// the overlay's `SLSSetWindowLevel`). No reply port in any of its 8 recorded requests: it is never answered.
    #[derive(Copy)]
    SetWindowLevel = 29212 {
        /// The window.
        wid: WindowId,
        /// The level.
        level: WindowLevel,
    }
}
request! {
    /// `GetWindowLevel` (29213): a window's level (283 samples). Reply: [`WordsReply`] of one word, the level (0, 20, 23, 24, 25,
    /// 2147483630, -2147483603, -2147483624 and -2147483626 recorded; the overlay's `SLSGetWindowLevel`).
    #[derive(Copy)]
    GetWindowLevel = 29213 {
        /// The window.
        wid: WindowId,
    }
}
/// The most windows one `SetWindowListTags` names: the stub takes a count up to `0x400`.
pub const MAX_LIST_WINDOWS: usize = 0x400;

request! {
    /// `SetWindowListTags` (29247): set or clear tag bits of a list of windows. Request: the number of windows (1 in all 436
    /// samples; the stub takes 0 to `0x400` and a size of `0x30 + 4 * count`, and no windows is a success that changes
    /// nothing), the window ids, the tags as a 64-bit word (low, then high) and a flag, 0 to set and 1 to clear (understood from the recorded values: `0x40 0x2000` and similar
    /// with 0, the same bits again with 1). No reply port in any of its 436 recorded
    /// requests: it is never answered.
    #[derive(Eq)]
    SetWindowListTags = 29247 {
        /// The windows.
        windows: Vec<WindowId> as List<MAX_LIST_WINDOWS>,
        /// The bits to change. Only the low 64 are sent.
        tags: WindowTags,
        /// Clear the bits instead of setting them.
        clear: bool,
    }
}

request! {
    /// `GetWindowTags` (29246): a window's tags (208 samples). Reply: [`WordsReply`] of two words, the 64 low tag bits
    /// (low word first; 0, 0x80000, 0x80001, 0x90000, 0x90401 recorded in the low word).
    #[derive(Copy)]
    GetWindowTags = 29246 {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `SetWindowEventMask` (29251): which events a window receives (159 samples). Request: the window and a 32-bit mask
    /// (`0x5c08`, `0xee5cffde`, `0xee5cfffe`, `0xee5effde`, ...). No reply port in any of its 159 recorded requests: it is
    /// never answered.
    #[derive(Copy)]
    SetWindowEventMask = 29251 {
        /// The window.
        wid: WindowId,
        /// The events the window receives.
        mask: EventMask,
    }
}
request! {
    /// `SetWindowResolution` (29479): a window's backing scale (80 samples). Request: the window and the scale as an `f32` on the
    /// wire (1.0 in 80 of 80; the overlay's `SLSSetWindowResolution` takes an `f64`). No reply port in any of its 80 recorded requests: it is never answered.
    #[derive(Copy)]
    SetWindowResolution = 29479 {
        /// The window.
        wid: WindowId,
        /// Backing pixels per point.
        resolution: PixelScale,
    }
}

request! {
    /// `GetWindowResolution` (29480): a window's backing scale (40 samples). Reply: [`ResolutionReply`].
    #[derive(Copy)]
    GetWindowResolution = 29480 {
        /// The window.
        wid: WindowId,
    }
}

/// The reply to [`GetWindowResolution`] (40 bytes): a status and the scale as an `f32` (1.0 in 10 of 10).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolutionReply {
    /// Backing pixels per point.
    pub resolution: PixelScale,
}

impl ReplyMessage for ResolutionReply {
    type Request = GetWindowResolution;

    fn encode(&self) -> Vec<u8> {
        ReplyMessage::encode(&WordsReply::<GetWindowResolution, 1>::new([self
            .resolution
            .word()]))
    }
}

request! {
    /// `SetWindowHasAlpha` (29261): whether a window has an alpha channel (8 samples, 1 in 2). Request: the window and a
    /// flag. No reply port in any of its 8 recorded requests: it is never answered. The overlay stores the opposite as `SLSSetWindowOpacity`.
    #[derive(Copy)]
    SetWindowHasAlpha = 29261 {
        /// The window.
        wid: WindowId,
        /// Whether it has an alpha channel.
        has_alpha: bool,
    }
}
request! {
    /// `GetWindowHasAlpha` (29262): the same (48 samples). Reply: a status and a one-byte boolean (the other bytes of
    /// the word are not written: `aaaaaa00` and `aaaaaa01` recorded).
    #[derive(Copy)]
    GetWindowHasAlpha = 29262 {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `GetWindowDepth` (29222): the depth of a window's backing (48 samples). Reply: [`WordsReply`] of one word, 4 in 12
    /// of 12 (recorded constant; not understood: bytes per pixel is the guess that fits a 32-bit backing).
    #[derive(Copy)]
    GetWindowDepth = 29222 {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `WindowIsOrderedIn` (29511): whether a window is on screen (331 samples). Reply: a status and a one-byte boolean.
    #[derive(Copy)]
    WindowIsOrderedIn = 29511 {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `GetWindowShapeBounds` (29259): the bounds of a window's frame on the desktop (207 samples; `0 0 0 0` before the first
    /// shape and `840 60 232 321` after a move and a shape). Reply: [`ShapeBoundsReply`].
    #[derive(Copy)]
    GetWindowShapeBounds = 29259 {
        /// The window.
        wid: WindowId,
    }
}

/// The reply to [`GetWindowShapeBounds`] (52 bytes): a status and four words, x and y as `i32`s and the width and height as
/// `u32`s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeBoundsReply {
    /// The window's frame on the desktop.
    pub rect: DesktopRect,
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

/// Which transform [`GetWindowTransform`] asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransformSelector(pub u32);

impl TransformSelector {
    /// The window's main transform, from desktop points to the window's own. Every sample asks for this one. Any other
    /// value is the id of a transform stored beside it (`SLSGetWindowTransform` always asks for 0), and the reply is the
    /// identity if none is stored under it.
    pub const MAIN: Self = Self(0x7fff_ff00);
}

impl Field for TransformSelector {
    fn from_word(word: u32) -> Self {
        Self(word)
    }
    fn word(self) -> u32 {
        self.0
    }
}

request! {
    /// `GetWindowTransform` (29234): the transform from the desktop to a window (4 samples). Reply:
    /// [`WindowTransformReply`].
    #[derive(Copy)]
    GetWindowTransform = 29234 {
        /// The window.
        wid: WindowId,
        /// Which transform.
        selector: TransformSelector,
    }
}

/// The reply to [`GetWindowTransform`] (64 bytes): a status, the flags of a stored transform (0 for the main one and for
/// one that is not stored, which are the only ones here) and the transform as six `f32`s in the order of a
/// `CGAffineTransform`. For a window at rest it is the translation by minus the window's origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowTransformReply {
    /// From desktop points to the window's.
    pub transform: euclid::Transform2D<f32, Desktop, WindowLocal>,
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

request! {
    /// `SetWindowIsOneShot` (29256): a one-shot window is released after its first order out (8 samples, 1 in 2).
    /// No reply port in any of its 8 recorded requests: it is never answered. The meaning is from the name; nothing records its effect.
    #[derive(Copy)]
    SetWindowIsOneShot = 29256 {
        /// The window.
        wid: WindowId,
        /// Whether it is a one-shot window.
        one_shot: bool,
    }
}
request! {
    /// `SetWindowColorProfile` (29452): the color space identifier of a window (8 samples, `0x7ba06ee3`). The same
    /// number `CGColorSpaceGetIdentifier` gives. No reply port in any of its 8 recorded requests: it is never answered.
    #[derive(Copy)]
    SetWindowColorProfile = 29452 {
        /// The window.
        wid: WindowId,
        /// The color space's identifier.
        color_space: ColorSpaceId,
    }
}
request! {
    /// `GetWindowColorProfile` (29453): the same (32 samples). Reply: [`WordsReply`] of one word, `0xdf7d28d9` in 8 of 8
    /// (the Big Sur VM's default, which `CreateWindow`'s reply also carries).
    #[derive(Copy)]
    GetWindowColorProfile = 29453 {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `PackagesEnableWindowOcclusionNotifications` (29471): ask for occlusion notifications for a window (32 samples, 1
    /// in 8). Reply: a status and a one-byte boolean, false in 8 of 8.
    #[derive(Copy)]
    PackagesEnableWindowOcclusionNotifications = 29471 {
        /// The window.
        wid: WindowId,
        /// Whether to enable them: 1 in every sample.
        enable: bool,
    }
}
request! {
    /// `GetWindowMovementGroup` (29387): the windows that move with a window (218 samples). Reply:
    /// [`MovementGroupReply`].
    #[derive(Copy)]
    GetWindowMovementGroup = 29387 {
        /// The window.
        wid: WindowId,
    }
}

/// The reply to [`WindowIsOrderedIn`] and [`GetWindowHasAlpha`] and
/// [`PackagesEnableWindowOcclusionNotifications`]: a status and a one-byte boolean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoolReply<R> {
    /// The value.
    pub value: bool,
    request: std::marker::PhantomData<R>,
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

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct BoolBody {
    ndr: NdrRecord,
    code: I32,
    value: u8,
    pad: [u8; 3],
}
const _: () = assert!(size_of::<BoolBody>() == 16);

impl<R: RequestMessage> ReplyMessage for BoolReply<R> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        let body = BoolBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            code: ReturnCode::SUCCESS.0.into(),
            value: u8::from(self.value),
            pad: [0; 3],
        };
        MessageBuilder::reply_to(R::ID).fixed(&body).build()
    }
}

/// The reply to [`GetWindowMovementGroup`] (56 bytes, complex): the window ids as an out-of-line array of
/// `u32`s, then a word that is the array's length in bytes. Recorded in the four recordings: an empty array in 206
/// of 218 replies and one window in 12. In the 6 of those 12 whose region the dump kept, the window is not the one asked
/// about (0x49 gives 0x4b, 0x4a gives 0x4c). Which windows join a group is not known: the server answers the empty group,
/// provisionally.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovementGroupReply {
    /// The windows.
    pub windows: Vec<WindowId>,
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

// ---------------------------------------------------------------------------------------------- regions

request! {
    /// `SetWindowOpaqueShape` (29225): the part of a window that is opaque (172 samples). Request (complex, one out-of-line
    /// region): the window and the region's byte count. The region is `80000000 2 7fffffff` (12 bytes, empty) in 124
    /// of 172 and a 68-byte one (a rectangle with rounded corners) in 48. No reply port in any of its 172 recorded requests: it is never answered. Stored on the window; what the renderer
    /// does with it is not decided.
    #[derive(Eq)]
    SetWindowOpaqueShape = 29225 {
        /// The window.
        wid: WindowId,
        /// The opaque part, in window coordinates.
        shape: Region<WindowLocal> as OutOfLine,
    }
}

request! {
    /// `SetWindowEventShape` (29425): the part of a window that receives events (56 samples). The same layout as
    /// [`SetWindowOpaqueShape`]. The recorded regions extend four points beyond the window on every side (`-4 -4`
    /// to the window size plus 4), which is the resize margin AppKit asks for. No reply port in any of its 56 recorded requests: it is never answered. Stored on the window.
    #[derive(Eq)]
    SetWindowEventShape = 29425 {
        /// The window.
        wid: WindowId,
        /// The event shape, in window coordinates.
        shape: Region<WindowLocal> as OutOfLine,
    }
}

/// `ShapeWindow` (29442): set a window's shape (92 samples). Request (complex, two out-of-line regions): the window, two
/// words, and the byte counts of the regions. The first region is the shape in window coordinates: it starts at
/// 0 0 in every sample (`0 0 326 215`, `0 0 232 321`, `0 0 1280 24`), and the window keeps its origin. The second
/// region is empty (size 0) in 92 of 92. The two words are (5, 1) in 84 requests and (1, 0) in 8; neither is understood.
/// Reply: a status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeWindow {
    /// The window.
    pub wid: WindowId,
    /// The shape in window coordinates: it starts at 0 0 in every sample.
    pub shape: Region<WindowLocal>,
    /// Not understood: 1 or 5.
    pub mode: u32,
    /// Not understood: 0, or 1 once.
    pub flag: bool,
}

impl RequestMessage for ShapeWindow {
    const ID: MessageId = MessageId(29442);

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

/// `CreateWindow` (29463): make a window (the first of an app's windows is among its first calls; 80 samples). Request
/// (complex, one out-of-line region): the backing type (2 in 48, 5 in 32; the stub accepts 2, 3 and 5), the region's byte
/// count, a flags word (`0x20d` in 8, `0x94` in 40, 0 in 32; the stub masks it into WSWindowCreate's flags, not
/// understood), a 64-bit tag word (0 in 80 of 80) and a word that goes to `WSCALayerBackingInitialize` (0 in 80 of 80).
/// The region is the window's initial shape, whose bytes the dump kept in 60 samples: with flags `0x94` a 1280x24 rectangle
/// (30 of 40: menu bar windows at their real size), with `0x20d` a 1x1 one (6 of 8) and with 0 the 12-byte encoded empty
/// region (24 of 32). A later `ShapeWindow` sets the real frame of the last two. The stub answers 1000 for a zero-size region (a null address) or bytes that
/// are no region, 1001 for a backing type other than 2, 3 and 5, and `MIG_TYPE_ERROR` for a descriptor that is not an
/// out-of-line region of the body's count; `tests/stub_errors.rs` has each. Reply: [`CreateWindowReply`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateWindow {
    /// The backing type.
    pub backing: BackingType,
    /// The initial shape: empty, 1x1 or 1280x24, at 0 0 in every sample, which does not say what its coordinates are relative
    /// to.
    pub shape: Region<Unestablished>,
    /// Not understood: `0x20d`, `0x94` or 0.
    pub flags: u32,
    /// The initial tags, none in 80 of 80. Only the low 64 are sent.
    pub tags: WindowTags,
    /// Not understood, 0 in 80 of 80.
    pub extra: u32,
}

impl RequestMessage for CreateWindow {
    const ID: MessageId = MessageId(29463);

    /// The checks of the stub after those of [`crate::body`], in its order: a backing type of 2, 3 or 5 (else status 1001), and
    /// a region that is present, not empty and readable (else status 1000).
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

/// `NDR`, then `CreateWindow`'s reply fields after its port descriptor.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct CreateReplyBody {
    ndr: NdrRecord,
    wid: U32,
    connection: U32,
    unknown: U32,
    one: U32,
    color_space: U32,
}
const _: () = assert!(size_of::<CreateReplyBody>() == 28);

/// The reply to [`CreateWindow`] (68 bytes, complex): a send right to a memory entry, then the window id, the owner's
/// connection id, a word that is `0x30007` in 80 of 80 and not
/// understood, a word that comes from the window (1 in 80 of 80, probably its resolution as an integer), and the
/// color space identifier (`0xdf7d28d9`, the same number `GetWindowColorProfile` answers). The memory entry is 0x28
/// bytes of the window's state, made with `mach_make_memory_entry_64`; what is in it is not known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreateWindowReply {
    /// The memory entry the relay makes, as the relay's handle.
    pub state: PortHandle,
    /// The new window.
    pub wid: WindowId,
    /// The connection that owns it.
    pub connection: ConnectionId,
    /// Not understood: `0x30007`.
    pub unknown: u32,
    /// Recorded constant 1.
    pub one: u32,
    /// The color space identifier.
    pub color_space: ColorSpaceId,
}

/// The size of the window state page `CreateWindow`'s reply names.
pub const WINDOW_STATE_PAGE_SIZE: u32 = 0x28;

impl ReplyMessage for CreateWindowReply {
    type Request = CreateWindow;

    fn encode(&self) -> Vec<u8> {
        let body = CreateReplyBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            wid: self.wid.0.into(),
            connection: self.connection.0.into(),
            unknown: self.unknown.into(),
            one: self.one.into(),
            color_space: self.color_space.0.into(),
        };
        MessageBuilder::reply_to(CreateWindow::ID)
            .port(self.state, Disposition::MoveSend)
            .fixed(&body)
            .build()
    }
}

// ------------------------------------------------------------------------------------------ properties

/// A value of a window property: what the recordings carry (a binary plist with one object).
#[derive(Clone, Debug, PartialEq)]
pub enum PropertyValue {
    /// A boolean.
    Bool(bool),
    /// A number.
    Real(f64),
    /// A string.
    String(String),
    /// Anything else, as the plist bytes.
    Other(Vec<u8>),
}

impl PropertyValue {
    /// Read the root object of a binary plist (`bplist00`) with [`crate::plist::read`]. Booleans, integers, reals and
    /// strings are decoded (an integer becomes a number); any other object, and a plist that does not read, is
    /// [`PropertyValue::Other`] with the bytes.
    #[must_use]
    pub fn from_plist(bytes: &[u8]) -> Self {
        use crate::plist::{Value, read};
        match read(bytes) {
            Some(Value::Boolean(flag)) => Self::Bool(flag),
            // `FadeDuration` arrives as an integer when it is whole; it is a number all the same.
            Some(Value::Integer(number)) => match (number.as_signed(), number.as_unsigned()) {
                (Some(number), _) => Self::Real(number as f64),
                (None, Some(number)) => Self::Real(number as f64),
                (None, None) => Self::Other(bytes.to_vec()),
            },
            Some(Value::Real(number)) => Self::Real(number),
            Some(Value::String(text)) => Self::String(text),
            _ => Self::Other(bytes.to_vec()),
        }
    }

    /// The value as a binary plist (`Other` as the bytes it holds).
    #[must_use]
    pub fn to_plist(&self) -> Vec<u8> {
        use crate::plist::{Value, write};
        match self {
            Self::Other(bytes) => bytes.clone(),
            Self::Bool(flag) => write(&Value::Boolean(*flag)),
            Self::String(text) => write(&Value::String(text.clone())),
            Self::Real(real) => write(&Value::Real(*real)),
        }
    }
}

request! {
    /// `SetWindowProperty` (29248): set a named property of a window (24 samples: `kCGSWindowTitle`, `SpacesUnmovable`,
    /// `CaptureOnlyEventRegion`, `SetsCursorInBackground`, ...). Request (complex, one out-of-line region): NDR, the window,
    /// the key as an inline string (a 4-byte offset that is 0, a length that counts the terminating NUL, the bytes
    /// padded to four) and the byte count of the value, which is a binary plist of one object. No reply port in any of its 96 recorded requests: it is never answered.
    SetWindowProperty = 29248 {
        /// The window.
        wid: WindowId,
        /// The key.
        key: String as Name,
        /// The value.
        value: PropertyValue as OutOfLine,
    }
}

impl Codec<PropertyValue> for OutOfLine {
    const REGIONS: usize = 1;
    fn read(body: &mut BodyReader<'_>) -> Result<PropertyValue, MigError> {
        body.region(1).map(PropertyValue::from_plist)
    }
    fn write(value: &PropertyValue, message: MessageBuilder) -> MessageBuilder {
        message.counted_region(&value.to_plist(), 1)
    }
}

request! {
    /// `DeleteWindowProperty` (29249): remove a property (16 samples, `kCGSActiveWindowLevel`). Request (simple): the window
    /// and the key as above. No reply port in any of its 16 recorded requests: it is never answered.
    #[derive(Eq)]
    DeleteWindowProperty = 29249 {
        /// The window.
        wid: WindowId,
        /// The key.
        key: String as Name,
    }
}

// ---------------------------------------------------------------------------------- the rest of the window routines

/// One of the rights to a window that [`GetWindowRightHolder`] asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowRight(pub u32);

impl WindowRight {
    /// Whether the server knows the right: 1, 2 or 4. The stub reads the owner for 1, and for 2 and 4 a connection of their
    /// own, or the owner if there is none. What the two allow is not known.
    #[must_use]
    pub const fn is_known(self) -> bool {
        matches!(self.0, 1 | 2 | 4)
    }
}

impl Field for WindowRight {
    fn from_word(word: u32) -> Self {
        Self(word)
    }
    fn word(self) -> u32 {
        self.0
    }
}

request! {
    /// `GetWindowRightHolder` (29216): the connection that has a right to a window (81 samples, 64 of them for right 4 and
    /// 17 for right 1). Reply: [`WordsReply`] of one word, the connection, or status 1000 for a window that does not exist
    /// or a right that is not known.
    #[derive(Copy)]
    GetWindowRightHolder = 29216 {
        /// The window.
        wid: WindowId,
        /// Which right.
        right: WindowRight,
    }
}

request! {
    /// `GetWindowOwner` (29270): the connection that owns a window (812 samples). Reply: [`WordsReply`] of three words:
    /// the owner's connection id (understood: it is the id `NewConnectionPort` gave, `0x3333` for Calculator, and 0 for
    /// WindowServer's own windows, the menu bar among them), the caller's access bits (`0x10000` in every sample) and the
    /// window's sharing state (1 in every sample). An unknown window (`0xffffffff` in 2 samples) gets the status 1000.
    #[derive(Copy)]
    GetWindowOwner = 29270 {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `CopyManagedDisplayForWindow` (29571): the display a window is on (8 samples). Reply: [`WordsReply`] of four
    /// words, all `0xffffffff` in 2 of 2: a 16-byte identifier that means no managed display, as far as the samples go.
    #[derive(Copy)]
    CopyManagedDisplayForWindow = 29571 {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `MoveWindowOnMatchingDisplayChangedSeed` (29207): move a window if the display configuration has not changed since
    /// `seed` (76 samples, no reply port). Two integer words, the point (`171 157`, `840 60`: after the move the window's
    /// bounds are `840 60 232 321`), and the seed, 4 in 19 of 19. The window moves to the point when the seed matches (the
    /// overlay's `SLSMoveWindowOnMatchingDisplayChangedSeed` moves whatever the seed).
    #[derive(Copy, Eq)]
    MoveWindowOnMatchingDisplayChangedSeed = 29207 {
        /// The window.
        wid: WindowId,
        /// Where its top-left corner goes.
        point: DesktopPoint,
        /// The display configuration the point was chosen for.
        seed: DisplayChangedSeed,
    }
}

request! {
    /// `SetWindowShadowParametersWithStretch` (29450): seven words (all 0 but the last, 4; 2 samples), stored as sent.
    #[derive(Copy)]
    SetWindowShadowParametersWithStretch = 29450 {
        /// The window.
        wid: WindowId,
        /// Not understood, 0 in the samples.
        w0: u32,
        /// Not understood, 0 in the samples.
        w1: u32,
        /// Not understood, 0 in the samples.
        w2: u32,
        /// Not understood, 0 in the samples.
        w3: u32,
        /// Not understood, 0 in the samples.
        w4: u32,
        /// Not understood, 0 in the samples.
        w5: u32,
        /// Not understood, 4 in the samples.
        w6: u32,
    }
}
request! {
    /// `WindowSetActiveShadowLegacy` (29644): a flag (68 samples, no reply port), stored.
    #[derive(Copy)]
    WindowSetActiveShadowLegacy = 29644 {
        /// The window.
        wid: WindowId,
        /// The flag. Not understood beyond the routine's name.
        active: bool,
    }
}
request! {
    /// `SetWindowHasKeyAppearance` (29378): whether a window draws as the key window (60 samples, no reply port), stored.
    #[derive(Copy)]
    SetWindowHasKeyAppearance = 29378 {
        /// The window.
        wid: WindowId,
        /// Whether it draws as the key window.
        key: bool,
    }
}
request! {
    /// `SetWindowHasMainAppearance` (29379): the same for main (48 samples), stored.
    #[derive(Copy)]
    SetWindowHasMainAppearance = 29379 {
        /// The window.
        wid: WindowId,
        /// Whether it draws as the main window.
        main: bool,
    }
}

request! {
    /// `WindowSetShadowProperties` (29224): a window's shadow properties as a binary plist out of line (32 samples). Request:
    /// the window and the plist's byte count. Stored as bytes; No reply port in any of its 32 recorded requests: it is never answered.
    #[derive(Eq)]
    WindowSetShadowProperties = 29224 {
        /// The window.
        wid: WindowId,
        /// The plist.
        plist: Vec<u8> as OutOfLine,
    }
}

/// `SetWindowCornerMask` (29227): the mask that rounds a window's corners (16 samples, 104 bytes, one out-of-line region).
/// Request: the window, the region's byte count, three more words (`0x17`, `0x17`, `0xf` in 8 samples; the third is `0xf`
/// in all) and four doubles (two pairs of equal values in 12 of 16; in the other 4 all four differ), carried as bytes;
/// the out-of-line bytes are the mask. Stored as sent. No reply port in any of its 16 recorded requests: it is never answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetWindowCornerMask {
    /// The window.
    pub wid: WindowId,
    /// The body after the byte count, as sent.
    pub parameters: Vec<u8>,
    /// The out-of-line mask.
    pub mask: Vec<u8>,
}

impl SetWindowCornerMask {
    /// How long the parameters are: three words and four doubles.
    const PARAMETERS: usize = 3 * size_of::<U32>() + 4 * size_of::<f64>();
}

impl RequestMessage for SetWindowCornerMask {
    const ID: MessageId = MessageId(29227);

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

/// The most bytes of region `SetWindowRegionInline` takes: `cmp ecx, 0x4000; ja` in `__XSetWindowRegionInline`.
const MAX_INLINE_REGION: usize = 0x4000;

request! {
    /// `SetWindowRegionInline` (29462): set a named region of a window, with the region inline (221 samples: `kPkgDragRegion`,
    /// `kPkgButtonRegion` and `kPkgActivationRegion`). Request: the window, the name as an inline string
    /// and the region as a byte count and the bytes of [`crate::region`]. No reply port in any of its 221 recorded requests: it is never answered. Stored on the window.
    #[derive(Eq)]
    SetWindowRegionInline = 29462 {
        /// The window.
        wid: WindowId,
        /// The region's name.
        name: String as Name,
        /// The region, in window coordinates (the `kPkg...` regions: the buttons at 7 6 to 61 22 in a title bar).
        region: Region<WindowLocal> as InlineRegion<MAX_INLINE_REGION>,
    }
}

request! {
    /// `DeleteWindowRegion` (29355): remove a named region (447 samples: the names of [`SetWindowRegionInline`], and
    /// `kCGSSpecialCommandRegion`, which no request sets). Request: the window and the name. No reply port in any of its 447 recorded requests: it is never answered.
    #[derive(Eq)]
    DeleteWindowRegion = 29355 {
        /// The window.
        wid: WindowId,
        /// The region's name.
        name: String as Name,
    }
}

request! {
    /// `OrderFrontConditionally` (29369): `SLSOrderFrontConditionally(cid, wid, arg)` (20 samples). Request: a process serial
    /// number (high 0, low the app's own: `0x2f02f` is TextEdit's in the recording), the window, and a 64-bit
    /// event time in nanoseconds, 0 at launch (`docs/internals/events-and-menus.md`). No reply
    /// port in any of its 20 recorded requests: it is never answered. The overlay orders the window in front whatever the time; so does the server.
    #[derive(Copy, Eq)]
    OrderFrontConditionally = 29369 {
        /// The sender's process serial number.
        psn: ProcessSerialNumber,
        /// The window.
        wid: WindowId,
        /// The time of the event that led to the order, or 0 where none did, as at launch.
        event_time: HostTime,
    }
}

request! {
    /// `PackagesSetWindowConstraints` (29607, 44 samples, no reply port): a window's size constraints. The window and twelve
    /// words that are six little-endian `f64`s in the samples (`0x406b8000_00000000` = 220.0, `0x40654000_00000000` = 170.0,
    /// ...: probably minimum and maximum width and height and two more); carried as words and stored.
    #[derive(Copy)]
    PackagesSetWindowConstraints = 29607 {
        /// The window.
        wid: WindowId,
        /// The low word of the first `f64`.
        w0: u32,
        /// The high word of the first `f64`.
        w1: u32,
        /// The low word of the second `f64`.
        w2: u32,
        /// The high word of the second `f64`.
        w3: u32,
        /// The low word of the third `f64`.
        w4: u32,
        /// The high word of the third `f64`.
        w5: u32,
        /// The low word of the fourth `f64`.
        w6: u32,
        /// The high word of the fourth `f64`.
        w7: u32,
        /// The low word of the fifth `f64`.
        w8: u32,
        /// The high word of the fifth `f64`.
        w9: u32,
        /// The low word of the sixth `f64`.
        w10: u32,
        /// The high word of the sixth `f64`.
        w11: u32,
    }
}

request! {
    /// `ReorderWindows` (29380): 24 bytes, no arguments (6 samples). What it reorders is not known.
    ReorderWindows = 29380
}

// ------------------------------------------------------------------------------------------------ calls

calls! {
    /// A decoded window routine.
    WindowCall {
        DeferredOrdering(DoDeferredOrdering),
        Create(CreateWindow),
        Shape(ShapeWindow),
        OpaqueShape(SetWindowOpaqueShape),
        EventShape(SetWindowEventShape),
        ShapeBounds(GetWindowShapeBounds),
        GetTransform(GetWindowTransform),
        Terminate(TerminateWindow),
        Order(OrderWindow),
        Commit(TransactionCommitAsync),
        BlockOrdering(BlockWindowOrdering),
        MouseFocus(SetMouseFocusWindow),
        Find(FindWindow),
        RoutingRecords(WindowRoutingRecordsForScreenLocation),
        SetLevel(SetWindowLevel),
        GetLevel(GetWindowLevel),
        SetTags(SetWindowListTags),
        GetTags(GetWindowTags),
        SetEventMask(SetWindowEventMask),
        SetResolution(SetWindowResolution),
        GetResolution(GetWindowResolution),
        SetHasAlpha(SetWindowHasAlpha),
        GetHasAlpha(GetWindowHasAlpha),
        GetDepth(GetWindowDepth),
        IsOrderedIn(WindowIsOrderedIn),
        SetOneShot(SetWindowIsOneShot),
        SetColorProfile(SetWindowColorProfile),
        GetColorProfile(GetWindowColorProfile),
        EnableOcclusion(PackagesEnableWindowOcclusionNotifications),
        MovementGroup(GetWindowMovementGroup),
        SetProperty(SetWindowProperty),
        DeleteProperty(DeleteWindowProperty),
        Owner(GetWindowOwner),
        RightHolder(GetWindowRightHolder),
        ManagedDisplay(CopyManagedDisplayForWindow),
        MoveOnSeed(MoveWindowOnMatchingDisplayChangedSeed),
        ShadowParameters(SetWindowShadowParametersWithStretch),
        ActiveShadow(WindowSetActiveShadowLegacy),
        KeyAppearance(SetWindowHasKeyAppearance),
        MainAppearance(SetWindowHasMainAppearance),
        ShadowProperties(WindowSetShadowProperties),
        CornerMask(SetWindowCornerMask),
        SetRegion(SetWindowRegionInline),
        DeleteRegion(DeleteWindowRegion),
        OrderFront(OrderFrontConditionally),
        Reorder(ReorderWindows),
        Constraints(PackagesSetWindowConstraints),
        MenuBars(SetMenuBars),
    }
}

/// The success reply of a routine that returns only its status.
#[must_use]
pub fn done<R: RequestMessage>() -> Vec<u8> {
    ReplyMessage::encode(&StatusReply::<R>::success())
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

#[cfg(test)]
mod tests {
    use sugarplum_models::{PortKind, SpaceMask};

    use super::*;
    use crate::request::{Call, decode};

    /// Calculator's window requests from the Big Sur recording `goal27-mig-paired-3`, in the relay's forwarded form
    /// (`harness/macos-probe/mig-fixture.py`); the same file the server's replay test uses.
    const FIXTURE: &str =
        include_str!("../../windowserver-mach/tests/fixtures/calculator-windows.txt");

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len() / 2)
            .map(|at| u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn every_recorded_window_request_decodes_and_encodes_back_to_the_recorded_bytes() {
        let mut seen = std::collections::BTreeSet::new();
        for line in FIXTURE.lines().filter(|line| !line.starts_with('#')) {
            let mut fields = line.split(' ');
            let id = MessageId(fields.next().unwrap().parse().unwrap());
            let request = hex(fields.next().unwrap());
            let decoded =
                decode(PortKind::Connection, id, &request).unwrap_or_else(|e| panic!("{id}: {e}"));
            seen.insert(id.0);
            let again = match decoded {
                Call::Window(call) => call.encode(),
                Call::Connection(call) => call.encode(),
                other => panic!("{id} decoded as {other:?}, not a window or connection call"),
            };
            // The request, byte for byte: what was decoded is what is encoded (the recordings test does this for all of them).
            assert_eq!(again, request, "encode of the decoded {id}");
        }
        // The fixture has every routine this module types but `SetKeyTranslationTable`, whose recorded table the dump cut short.
        assert_eq!(seen.len(), 57, "{seen:?}");
    }

    #[test]
    fn every_recorded_request_of_a_menu_decodes_and_encodes_back_to_the_recorded_bytes() {
        /// What Calculator sends while its View menu opens and closes, from the Big Sur recording `goal27-mig-menu3`.
        const MENU: &str =
            include_str!("../../windowserver-mach/tests/fixtures/calculator-menu.txt");
        let mut seen = std::collections::BTreeSet::new();
        for line in MENU.lines().filter(|line| !line.starts_with('#')) {
            let mut fields = line.split(' ');
            let id = MessageId(fields.next().unwrap().parse().unwrap());
            let request = hex(fields.next().unwrap());
            let decoded =
                decode(PortKind::Connection, id, &request).unwrap_or_else(|e| panic!("{id}: {e}"));
            seen.insert(id.0);
            assert_eq!(
                decoded.encode(),
                Some(request),
                "encode of the decoded {id}"
            );
        }
        assert_eq!(seen.len(), 14, "{seen:?}");
    }

    #[test]
    fn a_window_transform_is_asked_for_and_answered_as_recorded() {
        // The request of `goal27-mig-paired-3` for window 0x3f, whose bounds there start at 118 54, in the relay's form.
        let recorded = hex(concat!(
            "0000000028000000000000000000000000000000327200000000000001000000",
            "3f00000000ffff7f",
        ));
        let decoded = decode(PortKind::Connection, GetWindowTransform::ID, &recorded).unwrap();
        let request = GetWindowTransform {
            wid: WindowId(0x3f),
            selector: TransformSelector::MAIN,
        };
        assert_eq!(decoded, Call::Window(WindowCall::GetTransform(request)));
        assert_eq!(decoded.encode(), Some(recorded));
        // Its reply, and the one of `goal27-mig-paired-nohost` while the window was scaled, from the status on.
        for (transform, words) in [
            (
                [1.0, 0.0, 0.0, 1.0, -118.0, -54.0],
                "00000000000000000000803f00000000000000000000803f0000ecc2000058c2",
            ),
            (
                [11.815_763, 0.0, 0.0, 11.815_763, -4_563.279, -3_212.203],
                "00000000000000005e0d3d4100000000000000005e0d3d413b9a8ec53fc348c5",
            ),
        ] {
            let transform = euclid::Transform2D::from_array(transform);
            let reply = ReplyMessage::encode(&WindowTransformReply { transform });
            assert_eq!(reply.len(), 64);
            assert_eq!(Message::parse(&reply).unwrap().body[8..], hex(words));
        }
    }

    #[test]
    fn a_window_right_is_asked_for_and_answered_as_recorded() {
        // `goal27-mig-paired-3`: connection 0xfbab asks who has right 1 to window 0x49, and it is 0x3793.
        let recorded = hex(concat!(
            "0000000028000000000000000000000000000000207200000000000001000000",
            "4900000001000000",
        ));
        let decoded = decode(PortKind::Connection, GetWindowRightHolder::ID, &recorded).unwrap();
        let request = GetWindowRightHolder {
            wid: WindowId(0x49),
            right: WindowRight(1),
        };
        assert_eq!(decoded, Call::Window(WindowCall::RightHolder(request)));
        assert_eq!(decoded.encode(), Some(recorded));
        let reply = ReplyMessage::encode(&WordsReply::<GetWindowRightHolder, 1>::new([0x3793]));
        assert_eq!(reply.len(), 40);
        assert_eq!(
            Message::parse(&reply).unwrap().body[8..],
            hex("0000000093370000")
        );
        let known = (0..=5).filter(|&right| WindowRight(right).is_known());
        assert_eq!(known.collect::<Vec<_>>(), [1, 2, 4]);
    }

    #[test]
    fn a_found_window_is_answered_as_recorded() {
        // The recorded replies: window 0x40 of connection 0x3333 at 116 8, and nothing.
        let found = FoundWindow {
            wid: WindowId(0x40),
            owner: ConnectionId(0x3333),
            point: WindowPoint::new(116, 8),
        };
        let min = i32::MIN.cast_unsigned();
        for (found, words) in [
            (Some(found), [0, 116, 8, 0x40, 0x3333]),
            (None, [0, min, min, 0, 0]),
        ] {
            let reply = ReplyMessage::encode(&FindWindowReply(found));
            assert_eq!(reply.len(), 52);
            let body = Message::parse(&reply).unwrap().body;
            assert_eq!(body[8..], words.map(u32::to_le_bytes).concat());
        }
    }

    #[test]
    fn routing_records_hold_the_values_of_the_recorded_ones() {
        // The reply of `goal27-mig-paired-3` for the point 640 400.
        let recorded = hex(concat!(
            "62706c6973743030d20102030f5f100f526f7574696e67205265636f72647358",
            "57696e646f774944a104d3050607080d0e584c6f636174696f6e5a436f6e7465",
            "78742049445d436f6e6e656374696f6e204944d2090a0b0c5158515923408050",
            "0000000000234075a0000000000010001137",
            "93103f080d1f282a313a4553585a5c656e7073000000000000010100000000",
            "0000001000000000000000000000000000000075",
        ));
        let found = FoundWindow {
            wid: WindowId(0x3f),
            owner: ConnectionId(0x3793),
            point: WindowPoint::new(522, 346),
        };
        let ours = crate::plist::read(&routing_records(&found)).unwrap();
        assert_eq!(Some(&ours), crate::plist::read(&recorded).as_ref());
        // The coordinates are reals, as recorded, which the comparison above tells from integers.
        let records = ours.as_dictionary().unwrap()["Routing Records"].as_array();
        let location = &records.unwrap()[0].as_dictionary().unwrap()["Location"];
        assert_eq!(
            location.as_dictionary().unwrap()["X"].as_real(),
            Some(522.0)
        );
    }

    #[test]
    fn recorded_requests_have_the_fields_the_stubs_read() {
        let find = |wanted: u32| -> Vec<(Vec<u8>, Vec<u8>)> {
            FIXTURE
                .lines()
                .filter(|line| !line.starts_with('#'))
                .filter_map(|line| {
                    let mut fields = line.split(' ');
                    (fields.next().unwrap().parse::<u32>().unwrap() == wanted).then(|| {
                        (
                            hex(fields.next().unwrap()),
                            hex(fields.next().unwrap_or("")),
                        )
                    })
                })
                .collect()
        };
        // Calculator's CreateWindow: buffered backing 2 or 5, an empty region or 1x1, and the reply's recorded words.
        let (request, reply) = &find(29463)[0];
        let Call::Window(WindowCall::Create(create)) =
            decode(PortKind::Connection, CreateWindow::ID, request).unwrap()
        else {
            panic!()
        };
        assert!(
            create
                .shape
                .bounds()
                .is_none_or(|bounds| bounds.width() == 1 && bounds.height() == 1)
        );
        assert_eq!((create.tags.low_u64(), create.extra), (0, 0));
        let message = Message::parse(reply).unwrap();
        assert_eq!(message.header.size, 68);
        assert_eq!(&message.body[16..20], &0x3_0007_u32.to_le_bytes());
        // A reply built here has the recorded size.
        let ours = ReplyMessage::encode(&CreateWindowReply {
            state: PortHandle::memory(0).unwrap(),
            wid: WindowId(0x56),
            connection: ConnectionId(0x1f423),
            unknown: 0x3_0007,
            one: 1,
            color_space: ColorSpaceId(0xdf7d_28d9),
        });
        assert_eq!(Message::parse(&ours).unwrap().header.size, 68);
        assert_eq!(Message::parse(&ours).unwrap().body[..8], message.body[..8]);
        // GetWindowLevel's reply is a status and one word, 40 bytes.
        let reply = ReplyMessage::encode(&WordsReply::<GetWindowLevel, 1>::new([0]));
        assert_eq!(reply.len(), 40);
        // The kCGSWindowTitle property: key and a one-object plist.
        let title = find(29248)[0].0.clone();
        let Call::Window(WindowCall::SetProperty(property)) =
            decode(PortKind::Connection, SetWindowProperty::ID, &title).unwrap()
        else {
            panic!()
        };
        assert_eq!(property.key, "kCGSWindowTitle");
        assert!(matches!(property.value, PropertyValue::String(_)));
    }

    /// A one-object binary plist built by hand around `object`, independent of the writer.
    fn one_object(object: &[u8]) -> Vec<u8> {
        let mut plist = b"bplist00".to_vec();
        plist.extend_from_slice(object);
        let table = plist.len() as u64;
        plist.push(8);
        plist.extend_from_slice(&[0; 6]);
        plist.extend_from_slice(&[1, 1]);
        plist.extend_from_slice(&1u64.to_be_bytes());
        plist.extend_from_slice(&0u64.to_be_bytes());
        plist.extend_from_slice(&table.to_be_bytes());
        plist
    }

    #[test]
    fn plist_values_decode_booleans_reals_and_both_string_kinds() {
        let object = |bytes: &[u8]| PropertyValue::from_plist(&one_object(bytes));
        assert_eq!(object(&[0x09]), PropertyValue::Bool(true));
        assert_eq!(object(&[0x08]), PropertyValue::Bool(false));
        assert_eq!(
            object(&[0x53, b'a', b'b', b'c']),
            PropertyValue::String("abc".into())
        );
        assert_eq!(
            object(&[0x62, 0x00, 0x41, 0x00, 0x42]),
            PropertyValue::String("AB".into())
        );
        let mut real = vec![0x23];
        real.extend_from_slice(&0.236_f64.to_be_bytes());
        assert_eq!(object(&real), PropertyValue::Real(0.236));
        assert_eq!(object(&[0x10, 0x07]), PropertyValue::Real(7.0));
        let negative = [&[0x13][..], &(-7i64).to_be_bytes()].concat();
        assert_eq!(object(&negative), PropertyValue::Real(-7.0));
        // Past `i64::MAX`, which takes a 16-byte integer.
        let unsigned = [&[0x14][..], &(1i128 << 63).to_be_bytes()].concat();
        assert_eq!(object(&unsigned), PropertyValue::Real(2f64.powi(63)));
        // Not a plist, or an object that is not decoded: kept as bytes.
        assert_eq!(
            PropertyValue::from_plist(b"nope"),
            PropertyValue::Other(b"nope".to_vec())
        );
        assert!(matches!(object(&[0xa0]), PropertyValue::Other(_)));
    }

    #[test]
    fn the_recorded_devices_are_a_plist_and_the_display_state_has_its_seed_in_place() {
        use crate::session::{
            RECORDED_DEVICES, RECORDED_DISPLAY_SYSTEM_STATE, display_system_state,
        };
        assert!(RECORDED_DEVICES.starts_with(b"bplist00") && RECORDED_DEVICES.len() == 827);
        assert_eq!(RECORDED_DISPLAY_SYSTEM_STATE.len(), 2534);
        assert_eq!(&RECORDED_DISPLAY_SYSTEM_STATE[4..12], &8u64.to_le_bytes());
        assert_eq!(display_system_state(8), RECORDED_DISPLAY_SYSTEM_STATE);
        let other = display_system_state(0x1_0000_0009);
        assert_eq!(&other[4..12], &0x1_0000_0009_u64.to_le_bytes());
        assert_eq!(other[12..], RECORDED_DISPLAY_SYSTEM_STATE[12..]);
    }

    #[test]
    fn a_tag_list_sends_the_low_64_tags_low_word_first() {
        let mut tags = WindowTags::from_low_u64(0x2000_0000_0040);
        tags.insert(WindowTags::bit(64));
        let request = SetWindowListTags {
            windows: vec![WindowId(7)],
            tags,
            clear: true,
        };
        let bytes = request.encode();
        let message = Message::parse(&bytes).unwrap();
        // After the NDR record: the count, the window, the two tag words and the flag.
        let words: [U32; 5] = BodyReader::new(&message).unwrap().fixed().unwrap();
        assert_eq!(words, [1, 7, 0x40, 0x2000, 1]);
        assert_eq!(
            SetWindowListTags::decode(&message).unwrap().tags,
            WindowTags::from_low_u64(0x2000_0000_0040)
        );
    }

    #[test]
    fn event_types_without_a_name_survive_a_round_trip() {
        let request = SetWindowEventMask {
            wid: WindowId(7),
            mask: EventMask::from_bits_retain(0xee5c_ffde),
        };
        let bytes = request.encode();
        let message = Message::parse(&bytes).unwrap();
        let words: [U32; 2] = BodyReader::new(&message).unwrap().fixed().unwrap();
        assert_eq!(words, [7, 0xee5c_ffde]);
        assert_eq!(SetWindowEventMask::decode(&message), Ok(request));
    }

    #[test]
    fn the_routines_the_fixture_lacks_round_trip_too() {
        use crate::connection::{
            AppShowHideOp, CompleteServiceReq, ConnectionCall, CopyColorSpace,
            DequeueHideOrShowServiceReq,
        };
        let windows = [
            WindowCall::Owner(GetWindowOwner { wid: WindowId(7) }),
            WindowCall::IsOrderedIn(WindowIsOrderedIn { wid: WindowId(7) }),
            WindowCall::Reorder(ReorderWindows),
            WindowCall::OrderFront(OrderFrontConditionally {
                psn: sugarplum_models::ProcessSerialNumber {
                    high: 0,
                    low: 0x2f02f,
                },
                wid: WindowId(9),
                event_time: HostTime::from_nanos(0x12_7e19_cb79),
            }),
            WindowCall::SetRegion(SetWindowRegionInline {
                wid: WindowId(3),
                name: "kPkgDragRegion".into(),
                region: Region::from_box(sugarplum_models::WindowBox::new(
                    euclid::point2(0, 0),
                    euclid::point2(1280, 24),
                )),
            }),
            WindowCall::DeleteRegion(DeleteWindowRegion {
                wid: WindowId(3),
                name: "kPkgButtonRegion".into(),
            }),
        ];
        for call in windows {
            let id = Message::parse(&call.encode()).unwrap().header.id;
            let Call::Window(second) = decode(PortKind::Connection, id, &call.encode()).unwrap()
            else {
                panic!()
            };
            assert_eq!(call, second);
        }
        let connection = [
            ConnectionCall::ShowHide(AppShowHideOp {
                op: 7,
                psn: sugarplum_models::ProcessSerialNumber {
                    high: 0,
                    low: 0x33033,
                },
            }),
            ConnectionCall::CompleteService(CompleteServiceReq { id: 0xc, zero: 0 }),
            ConnectionCall::Dequeue(DequeueHideOrShowServiceReq),
            ConnectionCall::ColorSpace(CopyColorSpace {
                id: ColorSpaceId(0x7ba0_6ee3),
            }),
            ConnectionCall::Spaces(crate::connection::CopySpaces {
                mask: SpaceMask(0x0008_0007),
            }),
            ConnectionCall::SpacesForWindows(crate::connection::CopySpacesForWindows {
                mask: SpaceMask(0x0001_0007),
                windows: vec![WindowId(0x41)],
            }),
            ConnectionCall::SessionDictionary(crate::connection::CopySessionClientDictionary {
                audit_session: 100_006,
                uid: 501,
                zero: 0,
            }),
        ];
        for call in connection {
            let id = Message::parse(&call.encode()).unwrap().header.id;
            let port = if id == CopyColorSpace::ID || id.0 == 29016 {
                PortKind::Session
            } else {
                PortKind::Connection
            };
            let Call::Connection(second) = decode(port, id, &call.encode()).unwrap() else {
                panic!()
            };
            assert_eq!(call, second);
        }
        // The recorded color spaces are binary plists of the sizes the replies had.
        assert_eq!(
            crate::connection::recorded_color_space(ColorSpaceId(0x7ba0_6ee3)).map(<[u8]>::len),
            Some(3834)
        );
        assert_eq!(
            crate::connection::recorded_color_space(ColorSpaceId(0xdf7d_28d9)).map(<[u8]>::len),
            Some(61)
        );
    }
}
