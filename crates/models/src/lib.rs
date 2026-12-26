//! Plain data shared by WindowServer and its clients: IDs, desktop geometry, the
//! integer sets both sides use, times, runtime paths and environment variables.

#![forbid(unsafe_code)]

pub mod bitmap;
pub mod display;
pub mod env;
pub mod geometry;
pub mod id;
pub mod input;
pub mod mach;
pub mod menu_bar;
pub mod paths;
pub mod process;
pub mod space;
pub mod status;
pub mod status_item;
pub mod surfaces;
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
    BufferGeneration, ColorSpaceId, ConnectionId, ContextId, DisplayChangedSeed, DisplayId,
    DisplayUuid, FrameNumber, MessageId, Pid, PortHandle, PortName, ReturnCode, Seq, SessionId,
    SpaceId, SpaceUuid, StructuralRegionId, SurfaceId, SymbolicHotKey, TransformPlacement,
    UpdateSeed, WindowId,
};
pub use input::{
    EvdevCode, EventFlags, EventMask, EventType, InputSnapshot, KEYBOARD_TYPE, KeyAction,
    KeyFocusId, KeyFocusOptions, KeyboardType, Modifiers, MouseButton, MouseButtons,
    VirtualKeycode, XkbKeycode,
};
pub use mach::{MemoryAccess, PortKind};
pub use menu_bar::{MENU_BAR_HEIGHT, MenuBarLocal, MenuBarRecord, MenuBarRect, MenuBarTitle};
pub use process::ProcessSerialNumber;
pub use space::{SpaceMask, SpaceType};
pub use status::{CgError, ScreenshotError, ScreenshotFlags};
pub use status_item::{
    AppearanceTheme, StatusItemFlags, StatusItemPriority, StatusItemRegistration,
};
pub use surfaces::{Surface, Surfaces};
pub use time::HostTime;
pub use window::{
    BackingType, FrontOptions, GroupOrdering, InvalidOrderMode, OrderMode, OrderPlace, WindowLevel,
    WindowRole, WindowTags,
};
