//! What the server knows of a window's surfaces. It only keeps them: the app's readback library draws them into the
//! window's frame.

use euclid::Rect;
use sugarplum_models::{
    ContextId, DisplayId, OrderPlace, PixelScale, SurfaceId, WindowId, WindowLocal,
};

use crate::WindowKey;
use crate::scene::Scene;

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

impl Scene {
    /// Add a surface to a window, which is not ordered in and shows nothing. `None` if there is no such window.
    pub fn add_surface(&mut self, key: WindowKey) -> Option<SurfaceId> {
        let window = self.windows.get_mut(key)?;
        let id = self.next_surface;
        self.next_surface = SurfaceId(id.0.checked_add(1)?);
        window.surfaces.add(id, SurfaceState::default());
        Some(id)
    }

    /// Remove a surface of a window. Returns whether the window had it.
    pub fn remove_surface(&mut self, key: WindowKey, surface: SurfaceId) -> bool {
        self.windows
            .get_mut(key)
            .is_some_and(|win| win.surfaces.remove(surface).is_some())
    }

    /// Remove every surface of a window.
    pub fn remove_surfaces(&mut self, key: WindowKey) {
        if let Some(win) = self.windows.get_mut(key) {
            win.surfaces.clear();
        }
    }

    /// Set where a surface is in its window. Returns whether the window has it.
    pub fn set_surface_bounds(
        &mut self,
        key: WindowKey,
        surface: SurfaceId,
        bounds: Rect<i32, WindowLocal>,
    ) -> bool {
        let surface = self.surface_mut(key, surface);
        surface.map(|surface| surface.bounds = bounds).is_some()
    }

    /// Set whether a surface has no alpha channel. Returns whether the window has it.
    pub fn set_surface_opaque(&mut self, key: WindowKey, surface: SurfaceId, opaque: bool) -> bool {
        let surface = self.surface_mut(key, surface);
        surface
            .map(|surface| surface.state.opaque = opaque)
            .is_some()
    }

    /// Set how many pixels of a surface make a point, where 0 is for 1. Returns whether it was done: nothing changes for a
    /// value that is not from 1 to 16.
    pub fn set_surface_resolution(
        &mut self,
        key: WindowKey,
        surface: SurfaceId,
        resolution: PixelScale,
    ) -> bool {
        let resolution = if resolution.get() == 0.0 {
            PixelScale::new(1.0)
        } else {
            resolution
        };
        if !SurfaceState::RESOLUTIONS.contains(&resolution.get()) {
            return false;
        }
        let surface = self.surface_mut(key, surface);
        surface
            .map(|surface| surface.state.resolution = resolution)
            .is_some()
    }

    /// Set what a surface shows. Returns whether the window has it.
    pub fn bind_surface(
        &mut self,
        key: WindowKey,
        surface: SurfaceId,
        content: SurfaceContent,
    ) -> bool {
        let surface = self.surface_mut(key, surface);
        surface
            .map(|surface| surface.state.content = content)
            .is_some()
    }

    /// Order a surface in above or below `relative`, or all others of its window for [`SurfaceId::NONE`], or out. Returns
    /// whether it was done: nothing changes for a relative surface that is not ordered in, or for [`OrderPlace::Front`].
    pub fn order_surface(
        &mut self,
        key: WindowKey,
        surface: SurfaceId,
        place: OrderPlace,
        relative: SurfaceId,
    ) -> bool {
        self.windows
            .get_mut(key)
            .is_some_and(|win| win.surfaces.order(surface, place, relative))
    }

    fn surface_mut(&mut self, key: WindowKey, surface: SurfaceId) -> Option<&mut Surface> {
        self.windows.get_mut(key)?.surfaces.get_mut(surface)
    }
}
