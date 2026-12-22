//! Plain data shared by SkyLight and WindowServer: IDs, desktop geometry, the
//! integer sets both sides use, times, runtime paths and environment variables.

#![forbid(unsafe_code)]

pub mod bitmap;
pub mod display;
pub mod env;
pub mod geometry;
pub mod id;
pub mod input;
pub mod keymap;
pub mod mach;
pub mod menu_bar;
pub mod paths;
pub mod process;
pub mod space;
pub mod status;
pub mod time;
pub mod window;

pub use bitmap::Bitmap;
pub use display::{DisplayConfig, DisplayScale, DockOrientation, DockReason, RefreshRate};
pub use geometry::{
    Desktop, DesktopBox, DesktopBox32, DesktopLength, DesktopOffset, DesktopPoint, DesktopRect,
    DesktopSize, DesktopVector, LayerLocal, LayerRect, Pixel, PixelMap, PixelOffset, PixelScale,
    PixelSize, Stride, WindowBox, WindowLocal, WindowPoint, WindowSize, window_to_desktop,
};
pub use id::{
    ColorSpaceId, ConnectionId, ContextId, DisplayChangedSeed, DisplayId, DisplayUuid, MessageId,
    Pid, PortHandle, PortName, ReturnCode, Seq, SessionId, SpaceId, SpaceOwner, SpaceUuid,
    StructuralRegionId, SurfaceId, SymbolicHotKey, WindowId,
};
pub use input::{
    EvdevCode, EventFlags, EventMask, InputSnapshot, KEYBOARD_TYPE, KeyAction, KeyboardType,
    ModifierKey, Modifiers, MouseButton, MouseButtons, VirtualKeycode, XkbKeycode,
};
pub use keymap::Key;
pub use mach::{MemoryAccess, PortKind};
pub use menu_bar::{MENU_BAR_HEIGHT, MenuBarRecord, MenuBarRect};
pub use process::ProcessSerialNumber;
pub use space::{SpaceLevel, SpaceMask, SpaceType};
pub use status::{CgError, ScreenshotError, ScreenshotFlags};
pub use time::HostTime;
pub use window::{
    BackingType, FrontOptions, GroupOrdering, InvalidOrderMode, OrderPlace, SurfacePlace,
    WindowLevel, WindowTags, activation_tag,
};
