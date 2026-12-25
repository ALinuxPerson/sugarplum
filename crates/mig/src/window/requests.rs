//! The window requests, and the enum that decodes them.

mod base;
mod impls;

use euclid::Transform2D;
use sugarplum_models::{
    BackingType, ColorSpaceId, DesktopPoint, DisplayChangedSeed, EventMask, HostTime, OrderMode,
    PixelScale, ProcessSerialNumber, TransformPlacement, WindowId, WindowLevel, WindowLocal,
    WindowTags,
};

use super::{FadeTime, PropertyValue, WindowRight};
use crate::body::{InlineRegion, List, Name, OutOfLine};
use crate::formats::plist::Plist;
use crate::formats::region::{Region, Unestablished};
use crate::macros::{calls, request};
use crate::menu_bar::SetMenuBars;
use crate::transaction::TransactionCommitAsync;

use base::MAX_INLINE_REGION;
pub use base::*;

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
    /// pending, if the request is newer than what the server has done. Reply: [`WordsReply`](super::WordsReply) of one word, 1 if it was held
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
    /// `FindWindow` (29214): the front window under a point (`SLSFindWindowAndOwner`, 7 samples). Reply: [`FindWindowReply`](super::FindWindowReply).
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

request! {
    /// `WindowRoutingRecordsForScreenLocation` (29604): who gets an event at a point (45 samples). Reply:
    /// [`ArrayReply`](crate::session::ArrayReply) of a property list, see [`routing_records`](super::routing_records), or status 1000 if there is no window at the point.
    #[derive(Copy, Eq)]
    WindowRoutingRecordsForScreenLocation = 29604 {
        /// The point.
        point: DesktopPoint,
    }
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
    /// `GetWindowLevel` (29213): a window's level (283 samples). Reply: [`WordsReply`](super::WordsReply) of one word, the level (0, 20, 23, 24, 25,
    /// 2147483630, -2147483603, -2147483624 and -2147483626 recorded; the overlay's `SLSGetWindowLevel`).
    #[derive(Copy)]
    GetWindowLevel = 29213 {
        /// The window.
        wid: WindowId,
    }
}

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
    /// `GetWindowTags` (29246): a window's tags (208 samples). Reply: [`WordsReply`](super::WordsReply) of two words, the 64 low tag bits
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
    /// `GetWindowResolution` (29480): a window's backing scale (40 samples). Reply: [`ResolutionReply`](super::ResolutionReply).
    #[derive(Copy)]
    GetWindowResolution = 29480 {
        /// The window.
        wid: WindowId,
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
    /// `GetWindowDepth` (29222): the depth of a window's backing (48 samples). Reply: [`WordsReply`](super::WordsReply) of one word, 4 in 12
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
    /// shape and `840 60 232 321` after a move and a shape). Reply: [`ShapeBoundsReply`](super::ShapeBoundsReply).
    #[derive(Copy)]
    GetWindowShapeBounds = 29259 {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `GetWindowTransform` (29234): the transform from the desktop to a window (4 samples). Reply:
    /// [`WindowTransformReply`](super::WindowTransformReply).
    #[derive(Copy)]
    GetWindowTransform = 29234 {
        /// The window.
        wid: WindowId,
        /// Which transform: [`TransformPlacement::MAIN`] in every sample. Any other value is one that
        /// [`SetWindowTransform`] set (`SLSGetWindowTransform` always asks for 0), and the reply is the identity if none is
        /// stored under it.
        placement: TransformPlacement,
    }
}

request! {
    /// `SetWindowTransform` (29233, 92 samples, no reply port): draw a window scaled, moved or turned without changing its
    /// frame. AppKit animates TextEdit's window with it when it opens it, and slides one.
    ///
    /// The window keeps one transform for each placement. An identity removes it, and one that cannot be inverted is
    /// logged and changes nothing.
    #[derive(Copy)]
    SetWindowTransform = 29233 {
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
    /// `SetWindowListAlpha` (29241, no recording; the layout is from the stub): set how opaque a window is, at once or with a
    /// fade. In our runs it has no reply port.
    #[derive(Copy)]
    SetWindowListAlpha = 29241 {
        /// The window.
        wid: WindowId,
        /// The opacity from 0 to 1. The server clamps it.
        alpha: f32,
        /// How long the fade from the current opacity takes. Zero ends a fade and changes it at once.
        duration: FadeTime,
    }
}

request! {
    /// `GetWindowSnappingRects2` (29264, 4 samples): what a window can snap to while it is resized, which AppKit asks when a live
    /// resize starts. Reply: [`GetWindowSnappingRects2Reply`](super::GetWindowSnappingRects2Reply).
    #[derive(Copy, Eq)]
    GetWindowSnappingRects2 = 29264 {
        /// The window that is resized.
        wid: WindowId,
        /// The most rectangles to return: 32 in every sample. The server returns no more than [`MAX_SNAPPING_RECTS`](super::MAX_SNAPPING_RECTS).
        max_rects: u64,
        /// The most displays to return: 4 in every sample. The server returns no more than [`MAX_SNAPPING_RECTS`](super::MAX_SNAPPING_RECTS).
        max_screens: u64,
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
    /// `GetWindowColorProfile` (29453): the same (32 samples). Reply: [`WordsReply`](super::WordsReply) of one word, `0xdf7d28d9` in 8 of 8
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
    /// [`MovementGroupReply`](super::MovementGroupReply).
    #[derive(Copy)]
    GetWindowMovementGroup = 29387 {
        /// The window.
        wid: WindowId,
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

/// `CreateWindow` (29463): make a window (the first of an app's windows is among its first calls; 80 samples). Request
/// (complex, one out-of-line region): the backing type (2 in 48, 5 in 32; the stub accepts 2, 3 and 5), the region's byte
/// count, a flags word (`0x20d` in 8, `0x94` in 40, 0 in 32; the stub masks it into WSWindowCreate's flags, not
/// understood), a 64-bit tag word (0 in 80 of 80) and a word that goes to `WSCALayerBackingInitialize` (0 in 80 of 80).
/// The region is the window's initial shape, whose bytes the dump kept in 60 samples: with flags `0x94` a 1280x24 rectangle
/// (30 of 40: menu bar windows at their real size), with `0x20d` a 1x1 one (6 of 8) and with 0 the 12-byte encoded empty
/// region (24 of 32). A later `ShapeWindow` sets the real frame of the last two. The stub answers 1000 for a zero-size region (a null address) or bytes that
/// are no region, 1001 for a backing type other than 2, 3 and 5, and `MIG_TYPE_ERROR` for a descriptor that is not an
/// out-of-line region of the body's count; `tests/stub_errors.rs` has each. Reply: [`CreateWindowReply`](super::CreateWindowReply).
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

request! {
    /// `GetWindowRightHolder` (29216): the connection that has a right to a window (81 samples, 64 of them for right 4 and
    /// 17 for right 1). Reply: [`WordsReply`](super::WordsReply) of one word, the connection, or status 1000 for a window that does not exist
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
    /// `GetWindowOwner` (29270): the connection that owns a window (812 samples). Reply: [`WordsReply`](super::WordsReply) of three words:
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
    /// `CopyManagedDisplayForWindow` (29571): the display a window is on (8 samples). Reply: [`WordsReply`](super::WordsReply) of four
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
    /// the window and the plist's byte count. Stored as sent. No reply port in any of its 32 recorded requests: it is never answered.
    #[derive(Eq)]
    WindowSetShadowProperties = 29224 {
        /// The window.
        wid: WindowId,
        /// The properties.
        plist: Plist as OutOfLine,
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

request! {
    /// `SetWindowRegionInline` (29462): set a named region of a window, with the region inline (221 samples: `kPkgDragRegion`,
    /// `kPkgButtonRegion` and `kPkgActivationRegion`). Request: the window, the name as an inline string
    /// and the region as a byte count and the bytes of [`crate::formats::region`]. No reply port in any of its 221 recorded requests: it is never answered. Stored on the window.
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
    /// `WindowSetTrustedForObscuring` (29679, 2 samples in `goal27-mig-dock`, no reply port): say that a window may cover
    /// others without counting as something that hides them. Dock says it of one window. What it changes is not understood.
    /// The status is 1001 for a window that does not exist and 1002 for a process without the entitlement.
    #[derive(Copy, Eq)]
    WindowSetTrustedForObscuring = 29679 {
        /// The window.
        wid: WindowId,
        /// Whether it is trusted, true in every sample.
        trusted: bool,
    }
}

request! {
    /// `ReorderWindows` (29380): 24 bytes, no arguments (6 samples). What it reorders is not known.
    ReorderWindows = 29380
}
