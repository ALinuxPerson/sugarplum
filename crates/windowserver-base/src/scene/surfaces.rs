//! What the server knows of a window's surfaces. It only keeps them: the app's readback library draws them into the
//! window's frame.

use sugarplum_models::{ContextId, DisplayId, PixelScale, WindowId};

/// One surface of a window.
pub type Surface = sugarplum_models::Surface<SurfaceState>;

/// The surfaces of one window.
pub(crate) type Surfaces = sugarplum_models::Surfaces<SurfaceState>;

/// What the server knows of a surface besides its place.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceState {
    /// Whether it has no alpha channel.
    pub opaque: bool,
    /// How many of its pixels make a point. Nothing goes by it: the readback library draws at the window's resolution.
    pub resolution: PixelScale,
    /// What it shows.
    pub content: SurfaceContent,
}

impl SurfaceState {
    /// The resolutions a surface can have.
    pub(crate) const RESOLUTIONS: std::ops::RangeInclusive<f64> = 1.0..=16.0;
}

impl Default for SurfaceState {
    fn default() -> Self {
        Self {
            opaque: false,
            resolution: PixelScale::new(1.0),
            content: SurfaceContent::None,
        }
    }
}

/// What a surface shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SurfaceContent {
    /// Nothing.
    #[default]
    None,
    /// Another window.
    Window(WindowId),
    /// A display.
    Display(DisplayId),
    /// The layers of a CoreAnimation context.
    LayerContext(ContextId),
}
