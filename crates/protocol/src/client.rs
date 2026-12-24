//! Messages from apps to WindowServer.

use std::time::Duration;

use color::Rgba8;
use sugarplum_models::{
    BackingType, DesktopLength, DesktopPoint, DesktopRect, EventMask, FrontOptions, GroupOrdering,
    MenuBarRecord, MenuBarRect, MessageId, OrderPlace, Pid, PixelScale, PixelSize, PortKind,
    ReturnCode, ScreenshotFlags, Stride, WindowId, WindowLevel, WindowTags,
};
use zerocopy::little_endian::F64;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use crate::frame::opcode;
use crate::mach::{self, FrontAppOutcome};
use crate::{Decode, DecodeError, Encode, Frame, Message, Opcode};

/// What kind of app a client is, which decides whether it can own the menu bar. Launching
/// activates nobody: the front process changes only on a request ([`ClientMessage::ActivatePid`])
/// or a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppPolicy {
    /// An ordinary app, which owns the menu bar while it is the front app.
    Regular,
    /// A UI element or background-only app (`LSUIElement` or `LSBackgroundOnly`
    /// true). It can be made the front app, but never takes the menu bar: Big Sur gates the
    /// acquire on a regular-app flag (`0x40`) in `pkgForegroundSwitchNotifyProc`.
    UiElement,
}

/// A message from an app (or the screenshot tool) to WindowServer.
///
/// The sender's pid and the request sequence number are in the frame's
/// [`Header`](crate::Header).
#[derive(Clone, Debug, PartialEq)]
pub enum ClientMessage {
    /// Register the socket. Answered with [`Connected`](crate::Connected).
    Connect,
    /// This connection is the **presenter** of the sender's process: it fills the buffers of windows that process's
    /// Mach connection made (Apple's SkyLight owns the windows; a small library in the app reads its layers back and
    /// publishes them). Not an app: no registration, layout, activation or events. After it the connection may send
    /// [`Flush`](Self::Flush) for windows of the sender's pid that a Mach connection of that process owns, and nothing else.
    /// A connection presents once, for one process, and a process has one presenter; the presenter goes with the process's
    /// last Mach connection. Answered with [`Connected`](crate::Connected) (the display) if the header has a sequence number
    /// and the presenter was attached; refused, with a failed reply, if not. It is then sent
    /// [`FrameAccepted`](crate::ServerMessage::FrameAccepted) for each frame taken and
    /// [`WindowGone`](crate::ServerMessage::WindowGone) for each window that goes (and for a `Flush` of one that does not
    /// exist).
    Present,
    /// Sent once on connect, before any window message.
    AppPolicy(AppPolicy),
    /// Answered with the new ID and accepted [`Geometry`](crate::Geometry).
    Create {
        /// [`WindowId::NONE`] from a client. WindowServer assigns the ID.
        wid: WindowId,
        /// The requested bounds.
        rect: DesktopRect,
        /// A `CGSBackingType`.
        backing_type: BackingType,
    },
    /// Change window bounds.
    Shape {
        /// The window.
        wid: WindowId,
        /// The new bounds.
        rect: DesktopRect,
        /// Preserve the server's origin.
        keep_origin: bool,
    },
    /// Change a window's origin.
    Move {
        /// The window.
        wid: WindowId,
        /// The new top left corner.
        origin: DesktopPoint,
    },
    /// Stack a window.
    Order {
        /// The window.
        wid: WindowId,
        /// Where to put it.
        place: OrderPlace,
        /// The window `place` is relative to, or [`WindowId::NONE`].
        relative_to: WindowId,
    },
    /// Name a window.
    Title {
        /// The window.
        wid: WindowId,
        /// At most 23 bytes are carried.
        title: String,
    },
    /// Publish a frame for the current window size.
    Flush {
        /// The window.
        wid: WindowId,
        /// The size of the published pixels.
        size: PixelSize,
        /// Bytes per row; zero means tightly packed.
        stride: Stride,
        /// Changes whenever the producer replaces the shared file, even at the same size.
        generation: u32,
        /// The producer's frame counter.
        frame: u32,
    },
    /// Destroy a window.
    Release {
        /// The window.
        wid: WindowId,
    },
    /// Set a window's level.
    Level {
        /// The window.
        wid: WindowId,
        /// The new level.
        level: WindowLevel,
    },
    /// Make an app the front app, whether or not it has windows
    /// (`_SLPSSetFrontProcessWithOptions`). Its windows are raised only with
    /// [`FrontOptions::ALL_WINDOWS`]; otherwise the app orders its own.
    ActivatePid {
        /// The app to activate.
        target: Pid,
        /// The request's options.
        options: FrontOptions,
    },
    /// The owner of a window asks for the click activation WindowServer deferred
    /// (`SLSDoDeferredOrdering`). Sent while handling the mouse down, so the click completes
    /// before the mouse up. Nothing is answered.
    DeferredOrdering {
        /// The window the click is on.
        wid: WindowId,
    },
    /// Apply a transaction's operations as one step (`SLSTransactionCommit`), followed on the socket
    /// by `len` bytes: the operations, see [`transaction`](crate::transaction). Each applies as the
    /// single request would, to windows the sender owns.
    Transaction {
        /// The payload's length.
        len: u32,
    },
    /// Attach a window to another's ordering group (`SLSAddWindowToWindowOrderingGroup`); both belong
    /// to the sender. A window has one parent, so this moves it. A cycle is refused.
    AddToOrderingGroup {
        /// The window to attach the other to.
        parent: WindowId,
        /// The window that is attached.
        child: WindowId,
        /// Whether it sits above or below the parent.
        ordering: GroupOrdering,
    },
    /// Take a window out of the group it is attached to (`SLSRemoveFromOrderingGroup`).
    RemoveFromOrderingGroup {
        /// The window.
        wid: WindowId,
    },
    /// The windows attached under a window (`SLSCopyWindowGroup`, `orderingGroup`), answered with
    /// [`ServerMessage::OrderingGroup`](crate::ServerMessage::OrderingGroup).
    CopyOrderingGroup {
        /// The window.
        wid: WindowId,
    },
    /// Register or remove a sorted menu-bar window.
    StatusItem {
        /// The window.
        wid: WindowId,
        /// Add it to the menu bar, or take it out.
        registered: bool,
    },
    /// Answered with [`Geometry`](crate::Geometry).
    WindowBounds {
        /// The window.
        wid: WindowId,
    },
    /// Find the visible window at a desktop pixel. Answered with
    /// [`Hit`](crate::Hit).
    WindowAt {
        /// The pixel.
        point: DesktopPoint,
    },
    /// Answered with [`Metadata`](crate::Metadata).
    WindowMetadata {
        /// The window.
        wid: WindowId,
    },
    /// Set one of the properties that make a window fade out when it is ordered out. The server
    /// keeps both, and the fade is its to run.
    WindowFade {
        /// The window.
        wid: WindowId,
        /// The property and its value.
        property: FadeProperty,
    },
    /// Set whether a window is opaque.
    WindowOpacity {
        /// The window.
        wid: WindowId,
        /// Whether it is.
        opaque: bool,
    },
    /// Set a window's backing scale.
    WindowResolution {
        /// The window.
        wid: WindowId,
        /// Pixels per point.
        resolution: PixelScale,
    },
    /// Set or clear the tag bits in `mask`.
    WindowTags {
        /// The window.
        wid: WindowId,
        /// The bits to change.
        mask: WindowTags,
        /// Clear the bits instead of setting them.
        clear: bool,
    },
    /// A Spaces request, followed on the socket by `len` bytes of JSON.
    Spaces {
        /// The payload's length.
        len: u32,
    },
    /// Answered with [`PointerState`](crate::PointerState).
    PointerState,
    /// Answered with [`DockBounds`](crate::DockBounds).
    DockBounds,
    /// Set an app's background event mask and shape, which gives it the events
    /// in `mask` while the pointer is over the shape, wherever the windows are.
    /// An empty mask clears them. Followed on the socket by `len` bytes: the
    /// shape's rectangles, see [`background`](crate::background). With
    /// `keep_shape`, the payload is empty and the shape already set stays.
    BackgroundEvents {
        /// The connection ID the app set them for.
        cid: u32,
        /// The events it wants.
        mask: EventMask,
        /// Whether to keep the shape already set instead of replacing it.
        keep_shape: bool,
        /// The payload's length.
        len: u32,
    },
    /// Answered with [`BackgroundMask`](crate::BackgroundMask).
    BackgroundMask {
        /// The connection ID the app set the mask for.
        cid: u32,
    },
    /// What the app's menu bar looks like (`SLSSetMenuBars`), sent on every change. WindowServer
    /// keeps one record per connection and draws the owner's; this message never changes the owner.
    ///
    /// Frame: `wid` the image window, `x` the inactive image window, `y` the available space,
    /// `w` the flags, `arg0` the bits below (revealed 1, highlight 2, tint 4, reduce transparency 8, increased contrast 16, RTL 32, available space 64), `text` the highlight rectangle as four
    /// little-endian `f32` (x, y, width, height) then the tint as RGBA bytes.
    MenuBars(MenuBarRecord),
    /// A Mach message the relay received on one of its ports, followed on the socket by `len` bytes: the
    /// message and its out-of-line blob, see [`mach`](crate::mach). The sender's pid is the frame's
    /// [`Header::pid`](crate::Header), and a nonzero sequence number is the token a reply must carry
    /// (zero: the message had no reply port).
    MachRequest {
        /// The kind of port it arrived on.
        port: PortKind,
        /// The message's `msgh_id`.
        msgh_id: MessageId,
        /// The payload's length.
        len: u32,
    },
    /// The answer to [`ServerMessage::MachMemoryRead`](crate::ServerMessage::MachMemoryRead), from the relay,
    /// followed on the socket by `len` bytes. The token is the frame's sequence number.
    MachMemoryData {
        /// Whether the read was in bounds. If not, no bytes follow.
        ok: bool,
        /// The payload's length.
        len: u32,
    },
    /// The answer to [`ServerMessage::MachFrontApp`](crate::ServerMessage::MachFrontApp), from the relay. The token is
    /// the frame's sequence number.
    MachFrontAppReported {
        /// What became of the report.
        outcome: FrontAppOutcome,
    },
    /// Save the desktop to a PNG file.
    Screenshot {
        /// The file name, at most 23 bytes.
        name: String,
        /// What to include.
        flags: ScreenshotFlags,
    },
    /// Save the window list (stacking order, front to back) to a JSON file next to the screenshots.
    ///
    /// Frame: `text` the file name, at most 23 bytes, ending in `.json`.
    WindowList {
        /// The file name.
        name: String,
    },
}

/// The bits of `arg0` in a [`ClientMessage::MenuBars`](crate::ClientMessage::MenuBars) frame.
mod menu_bars {
    pub const REVEALED: i32 = 1;
    pub const HIGHLIGHT: i32 = 2;
    pub const TINT: i32 = 4;
    pub const REDUCE_TRANSPARENCY: i32 = 8;
    pub const INCREASED_CONTRAST: i32 = 16;
    pub const RTL: i32 = 32;
    pub const AVAILABLE_SPACE: i32 = 64;
}

/// The text field of [`ClientMessage::MenuBars`].
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct MenuBarsText {
    highlight: [zerocopy::little_endian::F32; 4],
    tint: [u8; 4],
    unused: [u8; 4],
}

/// The text field of [`ClientMessage::WindowResolution`].
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct ResolutionText {
    resolution: F64,
    unused: [u8; 16],
}

/// The text field of [`ClientMessage::WindowTags`].
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct TagsText {
    mask: [u8; 16],
    unused: [u8; 8],
}

/// A window property that decides how it leaves the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FadeProperty {
    /// `FadeOnOrderOut`: whether ordering the window out fades it.
    OnOrderOut(bool),
    /// `FadeDuration`: how long the fade lasts. The wire carries whole milliseconds.
    Duration(Duration),
}

impl FadeProperty {
    /// The property a window property named `key` sets, if it is one of the two the server runs fades from.
    /// `flag` is the value as a boolean (a missing one counts as false) and `seconds` as a number. HIToolbox sets
    /// `FadeDuration` to 0.236 and `FadeOnOrderOut` to true before it orders a menu out, and back to false after.
    /// Shared by the SkyLight overlay's `SLSSetWindowProperty` and the server's `SetWindowProperty` over Mach.
    #[must_use]
    pub fn from_property(key: &str, flag: Option<bool>, seconds: Option<f64>) -> Option<Self> {
        match key {
            "FadeOnOrderOut" => Some(Self::OnOrderOut(flag.unwrap_or(false))),
            "FadeDuration" => {
                // Over a minute is not a fade; clamp so the conversion is exact. A NaN becomes 0.
                let millis = (seconds? * 1000.0).round().clamp(0.0, 60_000.0);
                Some(Self::Duration(Duration::from_millis(millis as u64)))
            }
            _ => None,
        }
    }
}

impl ClientMessage {
    /// The window the message is about, or [`WindowId::NONE`].
    pub const fn wid(&self) -> WindowId {
        match *self {
            Self::Create { wid, .. }
            | Self::Shape { wid, .. }
            | Self::Move { wid, .. }
            | Self::Order { wid, .. }
            | Self::DeferredOrdering { wid }
            | Self::AddToOrderingGroup { child: wid, .. }
            | Self::RemoveFromOrderingGroup { wid }
            | Self::CopyOrderingGroup { wid }
            | Self::Title { wid, .. }
            | Self::Flush { wid, .. }
            | Self::Release { wid }
            | Self::Level { wid, .. }
            | Self::StatusItem { wid, .. }
            | Self::WindowBounds { wid }
            | Self::WindowMetadata { wid }
            | Self::WindowFade { wid, .. }
            | Self::WindowOpacity { wid, .. }
            | Self::WindowResolution { wid, .. }
            | Self::WindowTags { wid, .. } => wid,
            Self::Connect
            | Self::Present
            | Self::AppPolicy(_)
            | Self::ActivatePid { .. }
            | Self::Transaction { .. }
            | Self::WindowAt { .. }
            | Self::Spaces { .. }
            | Self::PointerState
            | Self::DockBounds
            | Self::BackgroundEvents { .. }
            | Self::BackgroundMask { .. }
            | Self::MenuBars(_)
            | Self::MachRequest { .. }
            | Self::MachMemoryData { .. }
            | Self::MachFrontAppReported { .. }
            | Self::Screenshot { .. }
            | Self::WindowList { .. } => WindowId::NONE,
        }
    }
}

impl Encode for ClientMessage {
    /// `Flush` carries its own counter in place of the header's sequence number.
    fn encode_into(&self, frame: &mut Frame) {
        frame.wid.set(self.wid().0);
        let op = match *self {
            Self::Connect => Opcode::Connect,
            Self::Present => Opcode::Present,
            Self::AppPolicy(policy) => {
                frame.arg0.set(i32::from(policy == AppPolicy::UiElement));
                Opcode::AppPolicy
            }
            Self::Create {
                rect, backing_type, ..
            } => {
                rect.encode_into(frame);
                frame.arg0.set(backing_type.into());
                Opcode::Create
            }
            Self::Shape {
                rect, keep_origin, ..
            } => {
                rect.encode_into(frame);
                frame.arg0.set(keep_origin.into());
                Opcode::Shape
            }
            Self::Move { origin, .. } => {
                frame.x.set(origin.x);
                frame.y.set(origin.y);
                Opcode::Move
            }
            Self::Order {
                place, relative_to, ..
            } => {
                frame.arg0.set(place.into());
                frame.w.set(relative_to.0);
                Opcode::Order
            }
            Self::Title { ref title, .. } => {
                frame.set_text(title);
                Opcode::Title
            }
            Self::Flush {
                size,
                stride,
                generation,
                frame: counter,
                ..
            } => {
                frame.w.set(size.width);
                frame.h.set(size.height);
                frame.arg0.set(stride.0.cast_signed());
                frame.x.set(generation as i32);
                frame.seq.set(counter);
                Opcode::Flush
            }
            Self::Release { .. } => Opcode::Release,
            Self::Level { level, .. } => {
                frame.arg0.set(level.into());
                Opcode::Level
            }
            Self::ActivatePid { target, options } => {
                frame.arg0.set(target.0 as i32);
                frame.x.set(options.bits().cast_signed());
                Opcode::ActivatePid
            }
            Self::DeferredOrdering { .. } => Opcode::DeferredOrdering,
            Self::Transaction { len } => {
                frame.w.set(len);
                Opcode::Transaction
            }
            Self::AddToOrderingGroup {
                parent, ordering, ..
            } => {
                frame.w.set(parent.0);
                frame.arg0.set(ordering.into());
                Opcode::AddToOrderingGroup
            }
            Self::RemoveFromOrderingGroup { .. } => Opcode::RemoveFromOrderingGroup,
            Self::CopyOrderingGroup { .. } => Opcode::CopyOrderingGroup,
            Self::StatusItem { registered, .. } => {
                frame.arg0.set(registered.into());
                Opcode::StatusItem
            }
            Self::WindowBounds { .. } => Opcode::WindowBounds,
            Self::WindowAt { point } => {
                frame.x.set(point.x);
                frame.y.set(point.y);
                Opcode::WindowAt
            }
            Self::WindowMetadata { .. } => Opcode::WindowMetadata,
            Self::WindowFade { property, .. } => {
                let (kind, millis) = match property {
                    FadeProperty::OnOrderOut(false) => (0, 0),
                    FadeProperty::OnOrderOut(true) => (1, 0),
                    FadeProperty::Duration(duration) => {
                        (2, u32::try_from(duration.as_millis()).unwrap_or(u32::MAX))
                    }
                };
                frame.arg0.set(kind);
                frame.w.set(millis);
                Opcode::WindowFade
            }
            Self::WindowOpacity { opaque, .. } => {
                frame.arg0.set(opaque.into());
                Opcode::WindowOpacity
            }
            Self::WindowResolution { resolution, .. } => {
                frame.text = zerocopy::transmute!(ResolutionText {
                    resolution: resolution.get().into(),
                    unused: [0; 16],
                });
                Opcode::WindowResolution
            }
            Self::WindowTags { mask, clear, .. } => {
                frame.text = zerocopy::transmute!(TagsText {
                    mask: mask.into(),
                    unused: [0; 8],
                });
                frame.arg0.set(clear.into());
                Opcode::WindowTags
            }
            Self::Spaces { len } => {
                frame.w.set(len);
                Opcode::Spaces
            }
            Self::PointerState => Opcode::PointerState,
            Self::DockBounds => Opcode::DockBounds,
            Self::BackgroundEvents {
                cid,
                mask,
                keep_shape,
                len,
            } => {
                frame.x.set(cid.cast_signed());
                frame.y.set(keep_shape.into());
                frame.arg0.set(mask.bits().cast_signed());
                frame.w.set(len);
                Opcode::BackgroundEvents
            }
            Self::BackgroundMask { cid } => {
                frame.x.set(cid.cast_signed());
                Opcode::BackgroundMask
            }
            Self::MenuBars(record) => {
                use menu_bars as bit;
                let mut bits = 0;
                for (set, flag) in [
                    (record.revealed, bit::REVEALED),
                    (record.highlight.is_some(), bit::HIGHLIGHT),
                    (record.tint.is_some(), bit::TINT),
                    (record.reduce_transparency, bit::REDUCE_TRANSPARENCY),
                    (record.increased_contrast, bit::INCREASED_CONTRAST),
                    (record.rtl, bit::RTL),
                    (record.available_space.is_some(), bit::AVAILABLE_SPACE),
                ] {
                    if set {
                        bits |= flag;
                    }
                }
                let highlight = record.highlight.unwrap_or_default();
                frame.text = zerocopy::transmute!(MenuBarsText {
                    highlight: [
                        highlight.x.into(),
                        highlight.y.into(),
                        highlight.width.into(),
                        highlight.height.into(),
                    ],
                    tint: record.tint.map_or([0; 4], Rgba8::to_u8_array),
                    unused: [0; 4],
                });
                frame.wid.set(record.image_window.0);
                frame.x.set(record.inactive_image_window.0.cast_signed());
                frame
                    .y
                    .set(record.available_space.map_or(0, |space| space.get()));
                frame.w.set(record.flags);
                frame.arg0.set(bits);
                Opcode::MenuBars
            }
            Self::MachRequest { port, msgh_id, len } => {
                frame.arg0.set(u32::from(port).cast_signed());
                frame.x.set(msgh_id.0);
                frame.w.set(len);
                Opcode::MachRequest
            }
            Self::MachMemoryData { ok, len } => {
                frame.arg0.set(i32::from(!ok));
                frame.w.set(len);
                Opcode::MachMemoryData
            }
            Self::MachFrontAppReported { outcome } => {
                let (kind, status) = match outcome {
                    FrontAppOutcome::Told(status) => (0, status.0),
                    FrontAppOutcome::Superseded => (1, 0),
                    FrontAppOutcome::Unavailable => (2, 0),
                };
                frame.arg0.set(kind);
                frame.x.set(status);
                Opcode::MachFrontAppReported
            }
            Self::Screenshot { ref name, flags } => {
                frame.set_text(name);
                frame.arg0.set(flags.bits() as i32);
                Opcode::Screenshot
            }
            Self::WindowList { ref name } => {
                frame.set_text(name);
                Opcode::WindowList
            }
        };
        frame.op.set(op.into());
    }
}

impl Decode for ClientMessage {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        let op = opcode(frame)?;
        let wid = WindowId(frame.wid.get());
        let arg0 = frame.arg0.get();
        let flag = arg0 != 0;
        let point = DesktopPoint::new(frame.x.get(), frame.y.get());
        Ok(match op {
            Opcode::Connect => Self::Connect,
            Opcode::Present => Self::Present,
            Opcode::AppPolicy => Self::AppPolicy(if arg0 == 1 {
                AppPolicy::UiElement
            } else {
                AppPolicy::Regular
            }),
            Opcode::Create => Self::Create {
                wid,
                rect: DesktopRect::decode(frame)?,
                backing_type: BackingType::from(arg0),
            },
            Opcode::Shape => Self::Shape {
                wid,
                rect: DesktopRect::decode(frame)?,
                keep_origin: flag,
            },
            Opcode::Move => Self::Move { wid, origin: point },
            Opcode::Order => Self::Order {
                wid,
                place: OrderPlace::try_from(arg0).map_err(|_| DecodeError::Value {
                    field: "order mode",
                    value: arg0.into(),
                })?,
                relative_to: WindowId(frame.w.get()),
            },
            Opcode::Title => Self::Title {
                wid,
                title: frame.text_str(),
            },
            Opcode::Flush => Self::Flush {
                wid,
                size: PixelSize::new(frame.w.get(), frame.h.get()),
                stride: Stride(u32::try_from(arg0).unwrap_or(0)),
                generation: frame.x.get() as u32,
                frame: frame.seq.get(),
            },
            Opcode::Release => Self::Release { wid },
            Opcode::Level => Self::Level {
                wid,
                level: WindowLevel::from(arg0),
            },
            Opcode::ActivatePid => Self::ActivatePid {
                target: Pid(u32::try_from(arg0).unwrap_or(0)),
                options: FrontOptions::from_bits_retain(frame.x.get().cast_unsigned()),
            },
            Opcode::DeferredOrdering => Self::DeferredOrdering { wid },
            Opcode::Transaction => Self::Transaction { len: frame.w.get() },
            Opcode::AddToOrderingGroup => Self::AddToOrderingGroup {
                parent: WindowId(frame.w.get()),
                child: wid,
                ordering: arg0.into(),
            },
            Opcode::RemoveFromOrderingGroup => Self::RemoveFromOrderingGroup { wid },
            Opcode::CopyOrderingGroup => Self::CopyOrderingGroup { wid },
            Opcode::StatusItem => Self::StatusItem {
                wid,
                registered: flag,
            },
            Opcode::WindowBounds => Self::WindowBounds { wid },
            Opcode::WindowAt => Self::WindowAt { point },
            Opcode::WindowMetadata => Self::WindowMetadata { wid },
            Opcode::WindowFade => Self::WindowFade {
                wid,
                property: match arg0 {
                    0 => FadeProperty::OnOrderOut(false),
                    1 => FadeProperty::OnOrderOut(true),
                    2 => FadeProperty::Duration(Duration::from_millis(frame.w.get().into())),
                    value => {
                        return Err(DecodeError::Value {
                            field: "fade property",
                            value: value.into(),
                        });
                    }
                },
            },
            Opcode::WindowOpacity => Self::WindowOpacity { wid, opaque: flag },
            Opcode::WindowResolution => {
                let text: ResolutionText = zerocopy::transmute!(frame.text);
                Self::WindowResolution {
                    wid,
                    resolution: PixelScale::new(text.resolution.get()),
                }
            }
            Opcode::WindowTags => {
                let text: TagsText = zerocopy::transmute!(frame.text);
                Self::WindowTags {
                    wid,
                    mask: text.mask.into(),
                    clear: flag,
                }
            }
            Opcode::Spaces => Self::Spaces { len: frame.w.get() },
            Opcode::PointerState => Self::PointerState,
            Opcode::DockBounds => Self::DockBounds,
            Opcode::BackgroundEvents => Self::BackgroundEvents {
                cid: frame.x.get().cast_unsigned(),
                mask: EventMask::from_bits_retain(arg0.cast_unsigned()),
                keep_shape: frame.y.get() != 0,
                len: frame.w.get(),
            },
            Opcode::BackgroundMask => Self::BackgroundMask {
                cid: frame.x.get().cast_unsigned(),
            },
            Opcode::MenuBars => {
                use menu_bars as bit;
                let text: MenuBarsText = zerocopy::transmute!(frame.text);
                let has = |flag: i32| arg0 & flag != 0;
                let [x, y, width, height] = text.highlight.map(|value| value.get());
                Self::MenuBars(MenuBarRecord {
                    image_window: wid,
                    inactive_image_window: WindowId(frame.x.get().cast_unsigned()),
                    available_space: has(bit::AVAILABLE_SPACE)
                        .then(|| DesktopLength::new(frame.y.get())),
                    flags: frame.w.get(),
                    revealed: has(bit::REVEALED),
                    highlight: has(bit::HIGHLIGHT).then_some(MenuBarRect {
                        x,
                        y,
                        width,
                        height,
                    }),
                    tint: has(bit::TINT).then_some(Rgba8::from_u8_array(text.tint)),
                    reduce_transparency: has(bit::REDUCE_TRANSPARENCY),
                    increased_contrast: has(bit::INCREASED_CONTRAST),
                    rtl: has(bit::RTL),
                })
            }
            Opcode::MachRequest => Self::MachRequest {
                port: PortKind::try_from(arg0.cast_unsigned()).map_err(|_| DecodeError::Value {
                    field: "mach port kind",
                    value: arg0.into(),
                })?,
                msgh_id: MessageId(frame.x.get()),
                len: frame.w.get(),
            },
            Opcode::MachMemoryData => Self::MachMemoryData {
                ok: arg0 == 0,
                len: frame.w.get(),
            },
            Opcode::MachFrontAppReported => Self::MachFrontAppReported {
                outcome: match arg0 {
                    0 => FrontAppOutcome::Told(ReturnCode(frame.x.get())),
                    1 => FrontAppOutcome::Superseded,
                    2 => FrontAppOutcome::Unavailable,
                    _ => {
                        return Err(DecodeError::Value {
                            field: "front app outcome",
                            value: arg0.into(),
                        });
                    }
                },
            },
            Opcode::Screenshot => Self::Screenshot {
                name: frame.text_str(),
                flags: ScreenshotFlags::from_bits_truncate(arg0 as u32),
            },
            Opcode::WindowList => Self::WindowList {
                name: frame.text_str(),
            },
            Opcode::PointerMotion
            | Opcode::PointerButton
            | Opcode::KeyboardKey
            | Opcode::AppActivate
            | Opcode::KeyboardLayout
            | Opcode::StatusFrame
            | Opcode::Reply
            | Opcode::ReplyFrame
            | Opcode::SpacesReply
            | Opcode::OrderingGroup
            | Opcode::PointerEntered
            | Opcode::PointerExited
            | Opcode::MachReply
            | Opcode::MachMemoryCreate
            | Opcode::MachMemoryWrite
            | Opcode::MachMemoryRead
            | Opcode::MachMemoryDestroy
            | Opcode::FrameAccepted
            | Opcode::WindowGone
            | Opcode::MachWake
            | Opcode::MachFrontApp
            | Opcode::MachSignal
            | Opcode::InputState => return Err(DecodeError::Direction(op)),
        })
    }
}

impl Message for ClientMessage {
    fn payload_len(&self) -> usize {
        match *self {
            Self::Spaces { len }
            | Self::Transaction { len }
            | Self::MachRequest { len, .. }
            | Self::MachMemoryData { len, .. }
            | Self::BackgroundEvents { len, .. } => len as usize,
            _ => 0,
        }
    }

    fn max_payload_len(&self) -> usize {
        match self {
            Self::MachRequest { .. } | Self::MachMemoryData { .. } => mach::MAX_PAYLOAD_LEN,
            _ => crate::spaces::MAX_PAYLOAD_LEN,
        }
    }
}
