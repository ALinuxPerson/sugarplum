//! Messages from apps to WindowServer.

use sugarplum_models::{
    BackingType, DesktopPoint, DesktopRect, OrderPlace, Pid, PixelSize, ScreenshotFlags, WindowId,
    WindowLevel, WindowTags,
};
use zerocopy::little_endian::F64;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use crate::frame::opcode;
use crate::{Decode, DecodeError, Encode, Frame, Message, Opcode};

/// How launching an app treats it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppPolicy {
    /// An ordinary app, activated when its first window appears.
    Regular,
    /// A UI element or background-only app (`LSUIElement` or `LSBackgroundOnly`
    /// true), which launching never activates.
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
        /// An AppKit status-item popup.
        status_popup: bool,
    },
    /// Publish a frame for the current window size.
    Flush {
        /// The window.
        wid: WindowId,
        /// The size of the published pixels.
        size: PixelSize,
        /// Bytes per row.
        stride: u32,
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
    /// Bring an app's windows forward and activate it.
    ActivatePid {
        /// The app to activate.
        target: Pid,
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
        resolution: f64,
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
    /// A zero mask clears them. Followed on the socket by `len` bytes: the
    /// shape's rectangles, see [`background`](crate::background). With
    /// `keep_shape`, the payload is empty and the shape already set stays.
    BackgroundEvents {
        /// The connection ID the app set them for.
        cid: u32,
        /// One bit per `CGEventType` number.
        mask: u32,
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
    /// Save the desktop to a PNG file.
    Screenshot {
        /// The file name, at most 23 bytes.
        name: String,
        /// What to include.
        flags: ScreenshotFlags,
    },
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
    /// `FadeDuration`, in milliseconds.
    DurationMs(u32),
}

impl ClientMessage {
    /// The window the message is about, or [`WindowId::NONE`].
    pub const fn wid(&self) -> WindowId {
        match *self {
            Self::Create { wid, .. }
            | Self::Shape { wid, .. }
            | Self::Move { wid, .. }
            | Self::Order { wid, .. }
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
            | Self::AppPolicy(_)
            | Self::ActivatePid { .. }
            | Self::WindowAt { .. }
            | Self::Spaces { .. }
            | Self::PointerState
            | Self::DockBounds
            | Self::BackgroundEvents { .. }
            | Self::BackgroundMask { .. }
            | Self::Screenshot { .. } => WindowId::NONE,
        }
    }
}

impl Encode for ClientMessage {
    /// `Flush` carries its own counter in place of the header's sequence number.
    fn encode_into(&self, frame: &mut Frame) {
        frame.wid.set(self.wid().0);
        let op = match *self {
            Self::Connect => Opcode::Connect,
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
            Self::Title {
                ref title,
                status_popup,
                ..
            } => {
                frame.set_text(title);
                frame.arg0.set(status_popup.into());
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
                frame.arg0.set(stride as i32);
                frame.x.set(generation as i32);
                frame.seq.set(counter);
                Opcode::Flush
            }
            Self::Release { .. } => Opcode::Release,
            Self::Level { level, .. } => {
                frame.arg0.set(level.into());
                Opcode::Level
            }
            Self::ActivatePid { target } => {
                frame.arg0.set(target.0 as i32);
                Opcode::ActivatePid
            }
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
                    FadeProperty::DurationMs(millis) => (2, millis),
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
                    resolution: resolution.into(),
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
                frame.arg0.set(mask.cast_signed());
                frame.w.set(len);
                Opcode::BackgroundEvents
            }
            Self::BackgroundMask { cid } => {
                frame.x.set(cid.cast_signed());
                Opcode::BackgroundMask
            }
            Self::Screenshot { ref name, flags } => {
                frame.set_text(name);
                frame.arg0.set(flags.bits() as i32);
                Opcode::Screenshot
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
                place: arg0.into(),
                relative_to: WindowId(frame.w.get()),
            },
            Opcode::Title => Self::Title {
                wid,
                title: frame.text_str(),
                status_popup: flag,
            },
            Opcode::Flush => Self::Flush {
                wid,
                size: PixelSize::new(frame.w.get(), frame.h.get()),
                stride: u32::try_from(arg0).unwrap_or(0),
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
            },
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
                    2 => FadeProperty::DurationMs(frame.w.get()),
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
                    resolution: text.resolution.get(),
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
                mask: arg0.cast_unsigned(),
                keep_shape: frame.y.get() != 0,
                len: frame.w.get(),
            },
            Opcode::BackgroundMask => Self::BackgroundMask {
                cid: frame.x.get().cast_unsigned(),
            },
            Opcode::Screenshot => Self::Screenshot {
                name: frame.text_str(),
                flags: ScreenshotFlags::from_bits_truncate(arg0 as u32),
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
            | Opcode::PointerEntered
            | Opcode::PointerExited
            | Opcode::InputState => return Err(DecodeError::Direction(op)),
        })
    }
}

impl Message for ClientMessage {
    fn payload_len(&self) -> usize {
        match *self {
            Self::Spaces { len } | Self::BackgroundEvents { len, .. } => len as usize,
            _ => 0,
        }
    }
}
