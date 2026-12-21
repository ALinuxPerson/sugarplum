//! Plain data shared by SkyLight and WindowServer: IDs, desktop geometry, the
//! integer sets both sides use, runtime paths and environment variables.

#![forbid(unsafe_code)]

pub mod display;
pub mod env;
pub mod geometry;
pub mod id;
pub mod input;
pub mod mach;
pub mod menu_bar;
pub mod paths;
pub mod space;
pub mod status;
pub mod window;

pub use display::{DisplayConfig, DockOrientation, DockReason};
pub use geometry::{
    Desktop, DesktopBox, DesktopOffset, DesktopPoint, DesktopRect, DesktopSize, DesktopVector,
    Pixel, PixelMap, PixelOffset, PixelScale, PixelSize,
};
pub use id::{
    ConnectionId, ContextId, DisplayId, DisplayUuid, MessageId, Pid, PortHandle, PortName,
    ReturnCode, Seq, SpaceId, SpaceOwner, SpaceUuid, SurfaceId, WindowId,
};
pub use input::{EvdevCode, InputSnapshot, ModifierKey, Modifiers, MouseButton, XkbKeycode};
pub use mach::PortKind;
pub use menu_bar::{MENU_BAR_HEIGHT, MenuBarRecord, MenuBarRect};
pub use space::{SpaceLevel, SpaceMask, SpaceType};
pub use status::{CgError, ScreenshotError, ScreenshotFlags};
pub use window::{
    BackingType, FrontOptions, GroupOrdering, InvalidOrderMode, OrderPlace, SurfacePlace,
    WindowLevel, WindowTags, activation_tag,
};
