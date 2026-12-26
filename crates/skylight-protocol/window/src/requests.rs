//! The window requests, and the enum that decodes them.

mod base;
mod impls;

use euclid::Transform2D;
use sugarplum_models::{
    BackingType, ColorSpaceId, DesktopPoint, DisplayChangedSeed, EventMask, GroupOrdering,
    HostTime, OrderMode, PixelScale, ProcessSerialNumber, TransformPlacement, WindowId,
    WindowLevel, WindowLocal, WindowTags,
};
use sugarplum_skylight_protocol_base::body::{InlineRegion, List, Name, OutOfLine};
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::formats::region::{Region, Unestablished};
use sugarplum_skylight_protocol_base::replies::{ArrayReply, WordsReply};
use sugarplum_skylight_protocol_base::{calls, request};
use sugarplum_skylight_protocol_menu_bar::SetMenuBars;
use sugarplum_skylight_protocol_transaction::TransactionCommitAsync;

use super::{FadeTime, PropertyValue, WindowRight};
use crate::replies::{
    FindWindowReply, GetWindowSnappingRects2Reply, MovementGroupReply, OrderingGroupReply,
    ResolutionReply, ShapeBoundsReply, WindowTransformReply,
};

use base::MAX_INLINE_REGION;
pub use base::*;

calls! {
    /// A decoded window routine.
    WindowCall -> WindowReply {
        DeferredOrdering(DoDeferredOrdering),
        Create(CreateWindow),
        Shape(ShapeWindow),
        OpaqueShape(SetWindowOpaqueShape),
        EventShape(SetWindowEventShape),
        ShapeBounds(GetWindowShapeBounds),
        GetTransform(GetWindowTransform),
        SetTransform(SetWindowTransform),
        SetAlpha(SetWindowListAlpha),
        SnappingRects(GetWindowSnappingRects2),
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
        OrderingGroup(GetWindowOrderingGroup),
        AddToOrderingGroup(AddWindowToWindowOrderingGroup),
        RemoveFromOrderingGroup(RemoveWindowFromWindowOrderingGroup),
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
        TrustedForObscuring(WindowSetTrustedForObscuring),
    }
}

request! {
    /// `DoDeferredOrdering` (29368): finish a click whose ordering the server left to the app.
    ///
    /// - **Client:** `SLSDoDeferredOrdering(cid, wid, force, activate, time, event number, activation number)`.
    /// - **Request:** 68 bytes. The event's time is unaligned, at 52. The stub tests `force` and `activate` against 0
    ///   as whole words.
    /// - **Reply:** none: the client does not wait.
    /// - **Samples:** 29. `force` and the event number are 0 in all (the probe posts events without numbers), and the
    ///   activation number is 0 where `activate` is 0 and otherwise counts up (`0xa` to `0x16`).
    #[derive(Copy)]
    DoDeferredOrdering = 29368 -> () {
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
    /// `TerminateWindow` (29205): release a window.
    ///
    /// - **Client:** `SLSReleaseWindow`.
    /// - **Reply:** none. The status is 0 for a window that does not exist or that the sender may not release, and
    ///   nothing happens then.
    /// - **Samples:** 24.
    #[derive(Copy, Eq)]
    TerminateWindow = 29205 -> () {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `OrderWindow` (29210): put a window above or below another, or take it off the screen.
    ///
    /// - **Client:** `SLSOrderWindow`.
    /// - **Reply:** a status: 1000 for a window that does not exist or that the sender may not order.
    /// - **Samples:** 5 in `goal27-mig-menu3`, the recording of Calculator's menu, all of a menu being taken off.
    #[derive(Copy, Eq)]
    OrderWindow = 29210 -> () {
        /// The window.
        wid: WindowId,
        /// Where to put it.
        mode: OrderMode,
        /// The window to place it against, or [`WindowId::NONE`].
        relative: WindowId,
    }
}

request! {
    /// `BlockWindowOrdering` (29367): hold back the ordering that a click left pending, if the request is newer than
    /// what the server has done.
    ///
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of one word: 1 if it was held back
    ///   and 0 if not.
    /// - **Samples:** 2 in `goal27-mig-menu3`. The number is 0 in both, and so is the reply's word.
    #[derive(Copy, Eq)]
    BlockWindowOrdering = 29367 -> WordsReply<Self, 1> {
        /// The number the server compares with a counter of the session's.
        number: i32,
    }
}

request! {
    /// `SetMouseFocusWindow` (29288): name the window that has the mouse.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 12.
    ///
    /// Calculator does this with its menu window when a menu opens. What the server uses it for is not understood.
    #[derive(Copy, Eq)]
    SetMouseFocusWindow = 29288 -> () {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `FindWindow` (29214): the front window under a point.
    ///
    /// - **Client:** `SLSFindWindowAndOwner`.
    /// - **Reply:** [`FindWindowReply`](super::FindWindowReply).
    /// - **Samples:** 7.
    #[derive(Copy, Eq)]
    FindWindow = 29214 -> FindWindowReply {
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

request! {
    /// `WindowRoutingRecordsForScreenLocation` (29604): who gets an event at a point.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a property list, see
    ///   [`routing_records`](super::routing_records), or status 1000 if there is no window at the point.
    /// - **Samples:** 45.
    #[derive(Copy, Eq)]
    WindowRoutingRecordsForScreenLocation = 29604 -> ArrayReply<Self> {
        /// The point.
        point: DesktopPoint,
    }
}

request! {
    /// `SetWindowLevel` (29212): set a window's level.
    ///
    /// - **Client:** `SLSSetWindowLevel`.
    /// - **Reply:** none.
    /// - **Samples:** 8, all of level 24.
    #[derive(Copy)]
    SetWindowLevel = 29212 -> () {
        /// The window.
        wid: WindowId,
        /// The level.
        level: WindowLevel,
    }
}
request! {
    /// `GetWindowLevel` (29213): a window's level.
    ///
    /// - **Client:** `SLSGetWindowLevel`.
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of one word, the level.
    /// - **Samples:** 283. The levels are 0, 20, 23, 24, 25, 2147483630, -2147483603, -2147483624 and -2147483626.
    #[derive(Copy)]
    GetWindowLevel = 29213 -> WordsReply<Self, 1> {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `SetWindowListTags` (29247): set or clear tag bits of a list of windows.
    ///
    /// - **Request:** the number of windows, their ids, the tags as a 64-bit word (low, then high) and a flag, 0 to set
    ///   and 1 to clear. The stub takes 0 to `0x400` windows and a size of `0x30 + 4 * count`. No windows is a success
    ///   that changes nothing.
    /// - **Reply:** none.
    /// - **Samples:** 436, each of one window.
    ///
    /// The flag is understood from the recorded values: `0x40 0x2000` and similar with 0, and the same bits again with
    /// 1.
    #[derive(Eq)]
    SetWindowListTags = 29247 -> () {
        /// The windows.
        windows: Vec<WindowId> as List<MAX_LIST_WINDOWS>,
        /// The bits to change. Only the low 64 are sent.
        tags: WindowTags,
        /// Clear the bits instead of setting them.
        clear: bool,
    }
}

request! {
    /// `GetWindowTags` (29246): a window's tags.
    ///
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of two words, the 64 low tag bits,
    ///   low word first.
    /// - **Samples:** 208. The low word is 0, 0x80000, 0x80001, 0x90000 or 0x90401.
    #[derive(Copy)]
    GetWindowTags = 29246 -> WordsReply<Self, 2> {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `SetWindowEventMask` (29251): which events a window receives.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 159, with masks such as `0x5c08`, `0xee5cffde`, `0xee5cfffe` and `0xee5effde`.
    #[derive(Copy)]
    SetWindowEventMask = 29251 -> () {
        /// The window.
        wid: WindowId,
        /// The events the window receives.
        mask: EventMask,
    }
}
request! {
    /// `SetWindowResolution` (29479): a window's backing scale.
    ///
    /// - **Client:** `SLSSetWindowResolution`, which takes an `f64`.
    /// - **Request:** the scale is an `f32` on the wire.
    /// - **Reply:** none.
    /// - **Samples:** 80, all of scale 1.0.
    #[derive(Copy)]
    SetWindowResolution = 29479 -> () {
        /// The window.
        wid: WindowId,
        /// Backing pixels per point.
        resolution: PixelScale,
    }
}

request! {
    /// `GetWindowResolution` (29480): a window's backing scale.
    ///
    /// - **Reply:** [`ResolutionReply`](super::ResolutionReply).
    /// - **Samples:** 40.
    #[derive(Copy)]
    GetWindowResolution = 29480 -> ResolutionReply {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `SetWindowHasAlpha` (29261): whether a window has an alpha channel.
    ///
    /// - **Client:** `SLSSetWindowOpacity`, which takes the opposite.
    /// - **Reply:** none.
    /// - **Samples:** 8, all with the flag 1.
    #[derive(Copy)]
    SetWindowHasAlpha = 29261 -> () {
        /// The window.
        wid: WindowId,
        /// Whether it has an alpha channel.
        has_alpha: bool,
    }
}
request! {
    /// `GetWindowHasAlpha` (29262): whether a window has an alpha channel, as [`SetWindowHasAlpha`] sets it.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 48. The stub does not write the other bytes of the boolean's word: `aaaaaa00` and `aaaaaa01` were
    ///   recorded.
    #[derive(Copy)]
    GetWindowHasAlpha = 29262 -> bool {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `GetWindowDepth` (29222): the depth of a window's backing.
    ///
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of one word, the depth.
    /// - **Samples:** 48, and the word is 4 in all.
    ///
    /// The unit is not understood: bytes per pixel is the guess that fits a 32-bit backing.
    #[derive(Copy)]
    GetWindowDepth = 29222 -> WordsReply<Self, 1> {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `WindowIsOrderedIn` (29511): whether a window is on screen.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 331.
    #[derive(Copy)]
    WindowIsOrderedIn = 29511 -> bool {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `GetWindowShapeBounds` (29259): the bounds of a window's frame on the desktop.
    ///
    /// - **Reply:** [`ShapeBoundsReply`](super::ShapeBoundsReply).
    /// - **Samples:** 207: `0 0 0 0` before the first shape, and `840 60 232 321` after a move and a shape.
    #[derive(Copy)]
    GetWindowShapeBounds = 29259 -> ShapeBoundsReply {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `GetWindowTransform` (29234): the transform from the desktop to a window.
    ///
    /// - **Client:** `SLSGetWindowTransform`.
    /// - **Reply:** [`WindowTransformReply`](super::WindowTransformReply).
    /// - **Samples:** 4.
    #[derive(Copy)]
    GetWindowTransform = 29234 -> WindowTransformReply {
        /// The window.
        wid: WindowId,
        /// Which transform: [`TransformPlacement::MAIN`] in every sample. Any other value is one that
        /// [`SetWindowTransform`] set (`SLSGetWindowTransform` always asks for 0), and the reply is the identity if none is
        /// stored under it.
        placement: TransformPlacement,
    }
}

request! {
    /// `SetWindowTransform` (29233): draw a window scaled, moved or turned without changing its frame.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 92. AppKit animates TextEdit's window with it when it opens it, and slides one.
    ///
    /// The window keeps one transform for each placement. An identity removes it, and one that cannot be inverted is
    /// logged and changes nothing.
    #[derive(Copy)]
    SetWindowTransform = 29233 -> () {
        /// Which of the window's transforms to set: `0x8000000` for the animation of the opening window and `0x8000001` for the
        /// slide.
        placement: TransformPlacement,
        /// Not understood: 0 in every sample. The server gives bit `0x4` a meaning of its own when it combines transforms.
        options: u32,
        /// The window.
        wid: WindowId,
        /// The inverse of what is drawn: it maps a point of the picture to the point of the window that is shown there, both
        /// from the window's top left corner. The opening animation starts at scale 1000 about the window's centre, so the
        /// picture starts at a thousandth of its size.
        transform: Transform2D<f32, WindowLocal, WindowLocal>,
    }
}

request! {
    /// `SetWindowListAlpha` (29241): set how opaque a window is, at once or with a fade.
    ///
    /// - **Reply:** none, in our runs.
    /// - **Samples:** none; the layout is from the stub.
    #[derive(Copy)]
    SetWindowListAlpha = 29241 -> () {
        /// The window.
        wid: WindowId,
        /// The opacity from 0 to 1. The server clamps it.
        alpha: f32,
        /// How long the fade from the current opacity takes. Zero ends a fade and changes it at once.
        duration: FadeTime,
    }
}

request! {
    /// `GetWindowSnappingRects2` (29264): what a window can snap to while it is resized.
    ///
    /// - **Reply:** [`GetWindowSnappingRects2Reply`](super::GetWindowSnappingRects2Reply).
    /// - **Samples:** 4.
    ///
    /// AppKit asks when a live resize starts.
    #[derive(Copy, Eq)]
    GetWindowSnappingRects2 = 29264 -> GetWindowSnappingRects2Reply {
        /// The window that is resized.
        wid: WindowId,
        /// The most rectangles to return: 32 in every sample. The server returns no more than [`MAX_SNAPPING_RECTS`](super::MAX_SNAPPING_RECTS).
        max_rects: u64,
        /// The most displays to return: 4 in every sample. The server returns no more than [`MAX_SNAPPING_RECTS`](super::MAX_SNAPPING_RECTS).
        max_screens: u64,
    }
}

request! {
    /// `SetWindowIsOneShot` (29256): make a window a one-shot window, which is released after its first order out.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 8. The flag was 1 in the 2 that were decoded.
    ///
    /// The meaning is from the name; nothing records its effect.
    #[derive(Copy)]
    SetWindowIsOneShot = 29256 -> () {
        /// The window.
        wid: WindowId,
        /// Whether it is a one-shot window.
        one_shot: bool,
    }
}
request! {
    /// `SetWindowColorProfile` (29452): the color space of a window.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 8, all of `0x7ba06ee3`.
    ///
    /// The identifier is the number `CGColorSpaceGetIdentifier` gives.
    #[derive(Copy)]
    SetWindowColorProfile = 29452 -> () {
        /// The window.
        wid: WindowId,
        /// The color space's identifier.
        color_space: ColorSpaceId,
    }
}
request! {
    /// `GetWindowColorProfile` (29453): the color space of a window.
    ///
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of one word, the identifier.
    /// - **Samples:** 32, and the identifier is `0xdf7d28d9` in all: the Big Sur VM's default, which `CreateWindow`'s
    ///   reply also carries.
    #[derive(Copy)]
    GetWindowColorProfile = 29453 -> WordsReply<Self, 1> {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `PackagesEnableWindowOcclusionNotifications` (29471): ask for occlusion notifications for a window.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 32, and the reply is false in all.
    #[derive(Copy)]
    PackagesEnableWindowOcclusionNotifications = 29471 -> bool {
        /// The window.
        wid: WindowId,
        /// Whether to enable them: 1 in every sample.
        enable: bool,
    }
}
request! {
    /// `GetWindowMovementGroup` (29387): the windows that move with a window.
    ///
    /// - **Reply:** [`MovementGroupReply`](super::MovementGroupReply).
    /// - **Samples:** 218.
    #[derive(Copy)]
    GetWindowMovementGroup = 29387 -> MovementGroupReply {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `GetWindowOrderingGroup` (29388): the windows that are ordered together with a window.
    ///
    /// - **Reply:** [`OrderingGroupReply`](super::OrderingGroupReply).
    /// - **Samples:** 88, and 12 in `goal27-mig-status-items`.
    #[derive(Copy, Eq)]
    GetWindowOrderingGroup = 29388 -> OrderingGroupReply {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `AddWindowToWindowOrderingGroup` (29393): attach a window to a parent, with which it is ordered from then on.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 28.
    #[derive(Copy, Eq)]
    AddWindowToWindowOrderingGroup = 29393 -> () {
        /// The window to attach.
        wid: WindowId,
        /// How it sits against the parent: above it in every sample.
        ordering: GroupOrdering,
        /// The parent.
        parent: WindowId,
    }
}
request! {
    /// `RemoveWindowFromWindowOrderingGroup` (29394): detach a window from its parent.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 60, and 4 in `goal27-mig-status-items`, also for windows with no parent.
    #[derive(Copy, Eq)]
    RemoveWindowFromWindowOrderingGroup = 29394 -> () {
        /// The window to detach.
        wid: WindowId,
    }
}

// ---------------------------------------------------------------------------------------------- regions

request! {
    /// `SetWindowOpaqueShape` (29225): the part of a window that is opaque.
    ///
    /// - **Request:** complex, one out-of-line region: the window and the region's byte count.
    /// - **Reply:** none.
    /// - **Samples:** 172. The region is `80000000 2 7fffffff` (12 bytes, empty) in 124 and a 68-byte one (a rectangle
    ///   with rounded corners) in 48.
    ///
    /// Stored on the window; what the renderer does with it is not decided.
    #[derive(Eq)]
    SetWindowOpaqueShape = 29225 -> () {
        /// The window.
        wid: WindowId,
        /// The opaque part, in window coordinates.
        shape: Region<WindowLocal> as OutOfLine,
    }
}

request! {
    /// `SetWindowEventShape` (29425): the part of a window that receives events.
    ///
    /// - **Request:** the same layout as [`SetWindowOpaqueShape`].
    /// - **Reply:** none.
    /// - **Samples:** 56. The regions extend four points beyond the window on every side (`-4 -4` to the window size
    ///   plus 4), which is the resize margin AppKit asks for.
    ///
    /// Stored on the window.
    #[derive(Eq)]
    SetWindowEventShape = 29425 -> () {
        /// The window.
        wid: WindowId,
        /// The event shape, in window coordinates.
        shape: Region<WindowLocal> as OutOfLine,
    }
}

/// `ShapeWindow` (29442): set a window's shape.
///
/// - **Request:** complex, two out-of-line regions: the window, two words, and the byte counts of the regions. The
///   first region is the shape in window coordinates.
/// - **Reply:** a status.
/// - **Samples:** 92. The shape starts at 0 0 in all (`0 0 326 215`, `0 0 232 321`, `0 0 1280 24`), and the window
///   keeps its origin. The second region is empty (size 0) in all. The two words are (5, 1) in 84 and (1, 0) in 8;
///   neither is understood.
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

/// `CreateWindow` (29463): make a window.
///
/// - **Request:** complex, one out-of-line region: the backing type (the stub accepts 2, 3 and 5), the region's byte
///   count, a flags word that the stub masks into WSWindowCreate's flags (not understood), a 64-bit tag word and a word
///   that goes to `WSCALayerBackingInitialize`. The region is the window's initial shape.
/// - **Reply:** [`CreateWindowReply`](super::CreateWindowReply), or status 1000 for a zero-size region (a null address)
///   or bytes that are no region, 1001 for a backing type other than 2, 3 and 5, and `MIG_TYPE_ERROR` for a descriptor
///   that is not an out-of-line region of the body's count; `meta/tests/stub_errors.rs` has each.
/// - **Samples:** 80. The backing type is 2 in 48 and 5 in 32, the flags are `0x20d` in 8, `0x94` in 40 and 0 in 32,
///   and the tags and the last word are 0 in all.
///
/// The first of an app's windows is among its first calls.
///
/// The dump kept the region's bytes in 60 samples: with flags `0x94` a 1280x24 rectangle (30 of 40: menu bar windows at
/// their real size), with `0x20d` a 1x1 one (6 of 8) and with 0 the 12-byte encoded empty region (24 of 32). A later
/// `ShapeWindow` sets the real frame of the last two.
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

// ------------------------------------------------------------------------------------------ properties

request! {
    /// `SetWindowProperty` (29248): set a named property of a window.
    ///
    /// - **Request:** complex, one out-of-line region: the window, the key as an inline string (a 4-byte offset that is
    ///   0, a length that counts the terminating NUL, the bytes padded to four) and the byte count of the value, which
    ///   is a binary plist of one object.
    /// - **Reply:** none.
    /// - **Samples:** 96, of `kCGSWindowTitle`, `SpacesUnmovable`, `CaptureOnlyEventRegion` and
    ///   `SetsCursorInBackground`.
    SetWindowProperty = 29248 -> () {
        /// The window.
        wid: WindowId,
        /// The key.
        key: String as Name,
        /// The value.
        value: PropertyValue as OutOfLine,
    }
}

request! {
    /// `DeleteWindowProperty` (29249): remove a property that [`SetWindowProperty`] set.
    ///
    /// - **Request:** simple: the window and the key, laid out as in [`SetWindowProperty`].
    /// - **Reply:** none.
    /// - **Samples:** 16, all of `kCGSActiveWindowLevel`.
    #[derive(Eq)]
    DeleteWindowProperty = 29249 -> () {
        /// The window.
        wid: WindowId,
        /// The key.
        key: String as Name,
    }
}

// ---------------------------------------------------------------------------------- the rest of the window routines

request! {
    /// `GetWindowRightHolder` (29216): the connection that has a right to a window.
    ///
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of one word, the connection, or
    ///   status 1000 for a window that does not exist or a right that is not known.
    /// - **Samples:** 81: 64 for right 4 and 17 for right 1.
    #[derive(Copy)]
    GetWindowRightHolder = 29216 -> WordsReply<Self, 1> {
        /// The window.
        wid: WindowId,
        /// Which right.
        right: WindowRight,
    }
}

request! {
    /// `GetWindowOwner` (29270): the connection that owns a window.
    ///
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of three words: the owner's
    ///   connection id, the caller's access bits and the window's sharing state. An unknown window gets status 1000.
    /// - **Samples:** 812. The access bits are `0x10000` and the sharing state is 1 in all. The window is unknown
    ///   (`0xffffffff`) in 2.
    ///
    /// The connection id is understood: it is the id `NewConnectionPort` gave, `0x3333` for Calculator, and 0 for
    /// WindowServer's own windows, the menu bar among them.
    #[derive(Copy)]
    GetWindowOwner = 29270 -> WordsReply<Self, 3> {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `CopyManagedDisplayForWindow` (29571): the display a window is on.
    ///
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of four words, a 16-byte
    ///   identifier.
    /// - **Samples:** 8. The words are `0xffffffff` in all, which means no managed display, as far as the samples go.
    #[derive(Copy)]
    CopyManagedDisplayForWindow = 29571 -> WordsReply<Self, 4> {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `MoveWindowOnMatchingDisplayChangedSeed` (29207): move a window if the display configuration has not changed
    /// since `seed`.
    ///
    /// - **Client:** `SLSMoveWindowOnMatchingDisplayChangedSeed`.
    /// - **Request:** the point is two integer words.
    /// - **Reply:** none.
    /// - **Samples:** 76, all with seed 4. The points include `171 157` and `840 60`: after the move to the second the
    ///   window's bounds are `840 60 232 321`.
    ///
    /// The window moves to the point when the seed matches.
    #[derive(Copy, Eq)]
    MoveWindowOnMatchingDisplayChangedSeed = 29207 -> () {
        /// The window.
        wid: WindowId,
        /// Where its top-left corner goes.
        point: DesktopPoint,
        /// The display configuration the point was chosen for.
        seed: DisplayChangedSeed,
    }
}

request! {
    /// `SetWindowShadowParametersWithStretch` (29450): set the parameters of a window's shadow.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 8. The seven words are 0 but for the last, which is 4.
    ///
    /// Stored as sent.
    #[derive(Copy)]
    SetWindowShadowParametersWithStretch = 29450 -> () {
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
    /// `WindowSetActiveShadowLegacy` (29644): choose a window's active or inactive shadow, by its name.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 68.
    ///
    /// Stored.
    #[derive(Copy)]
    WindowSetActiveShadowLegacy = 29644 -> () {
        /// The window.
        wid: WindowId,
        /// The flag. Not understood beyond the routine's name.
        active: bool,
    }
}
request! {
    /// `SetWindowHasKeyAppearance` (29378): whether a window draws as the key window.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 60.
    ///
    /// Stored.
    #[derive(Copy)]
    SetWindowHasKeyAppearance = 29378 -> () {
        /// The window.
        wid: WindowId,
        /// Whether it draws as the key window.
        key: bool,
    }
}
request! {
    /// `SetWindowHasMainAppearance` (29379): whether a window draws as the main window.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 48.
    ///
    /// Stored.
    #[derive(Copy)]
    SetWindowHasMainAppearance = 29379 -> () {
        /// The window.
        wid: WindowId,
        /// Whether it draws as the main window.
        main: bool,
    }
}

request! {
    /// `WindowSetShadowProperties` (29224): a window's shadow properties.
    ///
    /// - **Request:** complex, one out-of-line region that is a binary plist: the window and the plist's byte count.
    /// - **Reply:** none.
    /// - **Samples:** 32.
    ///
    /// Stored as sent.
    #[derive(Eq)]
    WindowSetShadowProperties = 29224 -> () {
        /// The window.
        wid: WindowId,
        /// The properties.
        plist: Plist as OutOfLine,
    }
}

/// `SetWindowCornerMask` (29227): the mask that rounds a window's corners.
///
/// - **Request:** 104 bytes, complex, one out-of-line region that is the mask: the window, the region's byte count,
///   three more words and four doubles, carried as bytes.
/// - **Reply:** none.
/// - **Samples:** 16. The three words are `0x17`, `0x17`, `0xf` in 8, and the third is `0xf` in all. The doubles are
///   two pairs of equal values in 12, and all four differ in the other 4.
///
/// Stored as sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetWindowCornerMask {
    /// The window.
    pub wid: WindowId,
    /// The body after the byte count, as sent.
    pub parameters: Vec<u8>,
    /// The out-of-line mask.
    pub mask: Vec<u8>,
}

request! {
    /// `SetWindowRegionInline` (29462): set a named region of a window, with the region inline.
    ///
    /// - **Request:** the window, the name as an inline string and the region as a byte count and the bytes of
    ///   [`sugarplum_skylight_protocol_base::formats::region`].
    /// - **Reply:** none.
    /// - **Samples:** 221, of `kPkgDragRegion`, `kPkgButtonRegion` and `kPkgActivationRegion`.
    ///
    /// Stored on the window.
    #[derive(Eq)]
    SetWindowRegionInline = 29462 -> () {
        /// The window.
        wid: WindowId,
        /// The region's name.
        name: String as Name,
        /// The region, in window coordinates (the `kPkg...` regions: the buttons at 7 6 to 61 22 in a title bar).
        region: Region<WindowLocal> as InlineRegion<MAX_INLINE_REGION>,
    }
}

request! {
    /// `DeleteWindowRegion` (29355): remove a named region.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 447, of the names of [`SetWindowRegionInline`] and of `kCGSSpecialCommandRegion`, which no
    ///   request sets.
    #[derive(Eq)]
    DeleteWindowRegion = 29355 -> () {
        /// The window.
        wid: WindowId,
        /// The region's name.
        name: String as Name,
    }
}

request! {
    /// `OrderFrontConditionally` (29369): put a window in front, by its name unless a newer ordering happened since the
    /// given time.
    ///
    /// - **Client:** `SLSOrderFrontConditionally(cid, wid, arg)`.
    /// - **Request:** a process serial number, the window, and a 64-bit event time in nanoseconds.
    /// - **Reply:** none.
    /// - **Samples:** 20. The high word of the serial number is 0 and the low word is the app's own (`0x2f02f` is
    ///   TextEdit's). The time is 0 at launch (`docs/internals/events-and-menus.md`).
    ///
    /// The server orders the window in front whatever the time.
    #[derive(Copy, Eq)]
    OrderFrontConditionally = 29369 -> () {
        /// The sender's process serial number.
        psn: ProcessSerialNumber,
        /// The window.
        wid: WindowId,
        /// The time of the event that led to the order, or 0 where none did, as at launch.
        event_time: HostTime,
    }
}

request! {
    /// `PackagesSetWindowConstraints` (29607): a window's size constraints.
    ///
    /// - **Request:** the window and twelve words that are six little-endian `f64`s in the samples.
    /// - **Reply:** none.
    /// - **Samples:** 44, with values such as `0x406b8000_00000000` (220.0) and `0x40654000_00000000` (170.0).
    ///
    /// The values are probably the minimum and maximum width and height and two more. They are carried as words and
    /// stored.
    #[derive(Copy)]
    PackagesSetWindowConstraints = 29607 -> () {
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
    /// `WindowSetTrustedForObscuring` (29679): say that a window may cover others without counting as something that
    /// hides them.
    ///
    /// - **Reply:** none. The status is 1001 for a window that does not exist and 1002 for a process without the
    ///   entitlement.
    /// - **Samples:** 2 in `goal27-mig-dock`. Dock says it of one window.
    ///
    /// What it changes is not understood.
    #[derive(Copy, Eq)]
    WindowSetTrustedForObscuring = 29679 -> () {
        /// The window.
        wid: WindowId,
        /// Whether it is trusted, true in every sample.
        trusted: bool,
    }
}

request! {
    /// `ReorderWindows` (29380): not understood beyond the name: what it reorders is not known.
    ///
    /// - **Request:** 24 bytes, no arguments.
    /// - **Reply:** none.
    /// - **Samples:** 6.
    ReorderWindows = 29380 -> ()
}
