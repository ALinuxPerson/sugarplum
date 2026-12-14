//! QuartzCore readback and the pixel storage behind each window's bitmap context.

use std::fs::File;
use std::io::{self, Write};
use std::sync::Arc;
use sugarplum_models::display::BYTES_PER_PIXEL;
use sugarplum_models::paths;
use sugarplum_models::{Pid, WindowId};
use sugarplum_sys::coregraphics::{self, Context};
use sugarplum_sys::darwin::{Point, Rect, Size};
use sugarplum_sys::quartzcore::{CaContext, Layer};
use sugarplum_sys::{cf, shm::Pixels};

/// A window's bitmap context and the pixels it draws into.
#[derive(Clone)]
pub struct Bitmap {
    context: Context,
    pixels: Arc<Pixels>,
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
}

impl Bitmap {
    fn dimensions(size: Size) -> (usize, usize) {
        let bounded = |value: f64| (value as usize).clamp(1, 4096);
        (bounded(size.width), bounded(size.height))
    }

    /// A bitmap of `size`, each side clamped to 1–4096 pixels. With a window ID
    /// its pixels are shared with WindowServer; without one they are private.
    pub fn new(size: Size, id: Option<WindowId>) -> Option<Self> {
        let (width, height) = Self::dimensions(size);
        let bytes = width * height * BYTES_PER_PIXEL as usize;
        // Only a window's bitmap is shared with the compositor.
        let shared = id.and_then(|id| {
            let path = paths::backing(Pid::current(), id).to_darling();
            paths::create_runtime_dirs(paths::runtime_dir().to_darling())
                .and_then(|()| Pixels::shared(path.as_ref(), bytes))
                .inspect_err(|error| {
                    tracing::warn!(wid = id.0, %error, "shared backing unavailable");
                })
                .ok()
        });
        let pixels = Arc::new(shared.unwrap_or_else(|| Pixels::private(bytes)));
        let context = Context::bitmap(&pixels, width, height)?;
        Some(Self {
            context,
            pixels,
            width,
            height,
        })
    }

    /// The CoreGraphics context as a CF object.
    pub const fn context(&self) -> &cf::Object {
        self.context.object()
    }

    /// Whether the bitmap already has the size `size` asks for.
    pub fn matches(&self, size: Size) -> bool {
        (self.width, self.height) == Self::dimensions(size)
    }

    /// Bytes per row.
    pub const fn stride(&self) -> usize {
        self.width * BYTES_PER_PIXEL as usize
    }

    /// A hash of the current pixels.
    pub fn digest(&self) -> u64 {
        self.pixels.digest()
    }

    /// Copy a completed, non-empty frame to the shared backing. CoreGraphics has
    /// completed this pass before it is announced to the compositor.
    pub fn publish(&self, id: WindowId) -> bool {
        if self.pixels.is_blank() {
            return false;
        }
        if let Err(error) = self.pixels.publish() {
            tracing::debug!(wid = id.0, %error, "backing flush failed");
        }
        if tracing::enabled!(tracing::Level::DEBUG) {
            let _ = (|| -> io::Result<()> {
                let mut dump = File::create(paths::dump(id).to_darling())?;
                dump.write_all(&(self.width as u32).to_le_bytes())?;
                dump.write_all(&(self.height as u32).to_le_bytes())?;
                self.pixels.write_to(&mut dump)
            })();
        }
        true
    }

    /// Clear the bitmap, draw the window's layer context (if any), then each
    /// surface rect bottom to top. Surface rects are window-relative with a
    /// top-left origin, in the same points as the bitmap's pixels.
    pub fn render(&self, context: Option<&CaContext>, popup: bool, surfaces: &[(Rect, CaContext)]) {
        self.pixels.clear();
        let layer = context.and_then(CaContext::layer);
        if layer.is_none() && surfaces.is_empty() {
            return;
        }
        if let Some(layer) = layer {
            self.context.saved(|| self.draw_window_layer(&layer, popup));
        }
        for (rect, context) in surfaces {
            self.render_surface(*rect, context);
        }
        self.context.flush();
    }

    fn draw_window_layer(&self, layer: &Layer, popup: bool) {
        layer.render_in(&self.context);
        // Software readback omits the menu material behind the labels.
        // Composite a neutral backdrop behind the text, inside the rounded edges.
        if popup && self.width > 12 && self.height > 12 {
            let inside = Rect {
                origin: Point { x: 6.0, y: 6.0 },
                size: Size {
                    width: (self.width - 12) as f64,
                    height: (self.height - 12) as f64,
                },
            };
            self.context.fill_behind(inside, 0.925);
        }
    }

    /// Draw one surface's `CAContext` layer tree, clipped to its rect.
    ///
    /// CoreGraphics' bitmap origin is bottom-left, so the window-relative
    /// top-left rect `(x, y, w, h)` maps to `(x, height - y - h)`. The bitmap
    /// has one pixel per window point, so no further scale applies.
    fn render_surface(&self, rect: Rect, context: &CaContext) {
        if rect.size.width < 1.0 || rect.size.height < 1.0 {
            return;
        }
        let Some(layer) = context.layer() else {
            return;
        };
        let device = Rect {
            origin: Point {
                x: rect.origin.x,
                y: self.height as f64 - rect.origin.y - rect.size.height,
            },
            size: rect.size,
        };
        self.context
            .clipped(device, || layer.render_in(&self.context));
    }
}

/// The sRGB color space window bitmaps use.
pub fn color_space() -> Option<cf::Object> {
    coregraphics::color_space()
}
