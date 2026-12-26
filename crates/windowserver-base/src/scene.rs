//! The windows: which there are, what they look like and how they are ordered.

mod groups;
mod stacking;
mod surfaces;
mod transform;
mod window;

pub use surfaces::{Surface, SurfaceContent, SurfaceState};
pub use transform::WindowTransform;
pub use window::{Window, WindowAttributes, WindowKey};

pub(crate) use groups::OrderingGroups;
pub(crate) use stacking::Stacking;
pub(crate) use transform::TransformError;
pub(crate) use window::{BackingGeneration, DEFAULT_COLOR_SPACE, Windows};
