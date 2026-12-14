//! Plain data shared by SkyLight and WindowServer: IDs, desktop geometry, the
//! integer sets both sides use, runtime paths and environment variables.

#![forbid(unsafe_code)]
#![warn(
    missing_docs,
    rustdoc::broken_intra_doc_links,
    clippy::missing_const_for_fn,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::mod_module_files
)]

pub mod display;
pub mod env;
pub mod geometry;
pub mod id;
pub mod input;
pub mod paths;
pub mod space;
pub mod status;
pub mod window;

pub use display::{DisplayConfig, DockOrientation, DockReason};
pub use geometry::{Desktop, DesktopPoint, DesktopRect, DesktopSize, DesktopVector};
pub use id::{
    ConnectionId, ContextId, DisplayId, DisplayUuid, Pid, Seq, SpaceId, SpaceOwner, SpaceUuid,
    SurfaceId, WindowId, WindowLevel,
};
pub use input::{EvdevCode, InputSnapshot, Modifiers, MouseButton, XkbKeycode};
pub use space::{SpaceLevel, SpaceMask, SpaceType};
pub use status::{CgError, ScreenshotError, ScreenshotFlags};
pub use window::{BackingType, OrderPlace, SurfacePlace, WindowTags};
