//! QuartzCore readback and the pixel storage behind each window's bitmap context.

use std::fs::File;
use std::io::{self, Write};
use std::sync::Arc;
use sugarplum_models::display::{BYTES_PER_PIXEL, MAX_BACKING_SIDE};
use sugarplum_models::paths;
use sugarplum_models::{Pid, PixelScale, PixelSize, WindowId};
use sugarplum_sys::coregraphics::{self, Context};
use sugarplum_sys::darwin::{Point, Rect, Size};
use sugarplum_sys::quartzcore::{CaContext, Layer};
use sugarplum_sys::{cf, shm::Pixels};

/// How much a render draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// Everything.
    Full,
    /// Without layer shadows, which cost far more than the rest of a frame
    /// because CoreGraphics blurs them on the CPU.
    Fast,
}

/// A window's bitmap context and the pixels it draws into.
#[derive(Clone)]
pub struct Bitmap {
    context: Context,
    pixels: Arc<Pixels>,
    /// The bitmap's size in backing pixels.
    pub size: PixelSize,
    /// Backing pixels per logical point.
    pub scale: PixelScale,
    logical: Size,
}

fn sanitize_scale(scale: PixelScale) -> PixelScale {
    if scale.get().is_finite() && scale.get() > 0.0 {
        scale
    } else {
        PixelScale::new(1.0)
    }
}

impl Bitmap {
    fn dimensions(size: Size, scale: PixelScale) -> PixelSize {
        let scale = sanitize_scale(scale).get();
        let bounded =
            |value: f64| ((value.max(0.0) * scale).round() as u32).clamp(1, MAX_BACKING_SIDE);
        PixelSize::new(bounded(size.width), bounded(size.height))
    }

    /// The pixel width and height as the `usize` pair CoreGraphics takes.
    const fn cg_dimensions(&self) -> (usize, usize) {
        (self.size.width as usize, self.size.height as usize)
    }

    /// A bitmap for logical `size` points at `scale` backing pixels per point,
    /// each side clamped to 1–`MAX_BACKING_SIDE` pixels. With a window ID its
    /// pixels are shared with WindowServer; without one they are private.
    pub fn new(size: Size, scale: PixelScale, id: Option<WindowId>) -> Option<Self> {
        let scale = sanitize_scale(scale);
        let pixel_size = Self::dimensions(size, scale);
        let (width, height) = (pixel_size.width as usize, pixel_size.height as usize);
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
        context.set_base_scale(scale.get());
        Some(Self {
            context,
            pixels,
            size: pixel_size,
            scale,
            logical: Size {
                width: f64::from(pixel_size.width) / scale.get(),
                height: f64::from(pixel_size.height) / scale.get(),
            },
        })
    }

    /// A fresh CoreGraphics bitmap context backed by the same pixels, scaled for
    /// point-coordinate drawing callers such as `SLWindowContextCreate`.
    pub fn drawing_context(&self) -> Option<cf::Object> {
        let (width, height) = self.cg_dimensions();
        let context =
            Context::bitmap_with_device_scale(&self.pixels, width, height, self.scale.get())?;
        Some(context.object().clone())
    }

    /// Whether the bitmap already has the pixel dimensions and scale `(size, scale)` asks for.
    pub fn matches(&self, size: Size, scale: PixelScale) -> bool {
        let scale = sanitize_scale(scale);
        self.size == Self::dimensions(size, scale)
            && (self.scale.get() - scale.get()).abs() < f64::EPSILON
    }

    /// Bytes per row.
    pub const fn stride(&self) -> usize {
        self.size.width as usize * BYTES_PER_PIXEL as usize
    }

    /// Whether the pixels differ from the published ones.
    pub fn changed(&self) -> bool {
        self.pixels.differs_from_published()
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
                dump.write_all(&self.size.width.to_le_bytes())?;
                dump.write_all(&self.size.height.to_le_bytes())?;
                self.pixels.write_to(&mut dump)
            })();
        }
        true
    }

    /// Clear the bitmap, draw the window's layer context (if any), then each
    /// surface rect bottom to top. Surface rects are window-relative in logical
    /// points with a top-left origin.
    pub fn render(
        &self,
        context: Option<&CaContext>,
        popup: bool,
        surfaces: &[(Rect, CaContext)],
        detail: Detail,
    ) {
        self.pixels.clear();
        let layer = context.and_then(CaContext::layer);
        if layer.is_none() && surfaces.is_empty() {
            return;
        }
        if let Some(layer) = layer {
            self.context.saved(|| {
                self.context.scale(self.scale.get());
                self.draw_window_layer(&layer, popup, detail);
            });
        }
        for (rect, context) in surfaces {
            self.context.saved(|| {
                self.context.scale(self.scale.get());
                self.render_surface(*rect, context, detail);
            });
        }
        self.context.flush();
    }

    fn draw_window_layer(&self, layer: &Layer, popup: bool, detail: Detail) {
        layer.render_in(&self.context, detail == Detail::Full);
        // Software readback omits the menu material behind the labels.
        // Composite a neutral backdrop behind the text, inside the rounded edges.
        if popup && self.logical.width > 12.0 && self.logical.height > 12.0 {
            let inside = Rect {
                origin: Point { x: 6.0, y: 6.0 },
                size: Size {
                    width: self.logical.width - 12.0,
                    height: self.logical.height - 12.0,
                },
            };
            self.context.fill_behind(inside, 0.925);
        }
    }

    /// Draw one surface's `CAContext` layer tree, clipped to its rect.
    ///
    /// CoreGraphics' bitmap origin is bottom-left in scaled user-space points,
    /// so the window-relative top-left point rect `(x, y, w, h)` maps to
    /// `(x, logical.height - y - h)`.
    fn render_surface(&self, rect: Rect, context: &CaContext, detail: Detail) {
        if rect.size.width < 1.0 || rect.size.height < 1.0 {
            return;
        }
        let Some(layer) = context.layer() else {
            return;
        };
        let device = Rect {
            origin: Point {
                x: rect.origin.x,
                y: self.logical.height - rect.origin.y - rect.size.height,
            },
            size: rect.size,
        };
        self.context.clipped(device, || {
            layer.render_in(&self.context, detail == Detail::Full)
        });
    }
}

/// The sRGB color space window bitmaps use.
pub fn color_space() -> Option<cf::Object> {
    coregraphics::color_space()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retina_bitmap_sizes_and_matches_by_scale() {
        let one_x = Bitmap::new(
            Size {
                width: 100.0,
                height: 50.0,
            },
            PixelScale::new(1.0),
            None,
        )
        .expect("1x bitmap");
        assert_eq!((one_x.size, one_x.stride()), (PixelSize::new(100, 50), 400));
        assert!(one_x.matches(
            Size {
                width: 100.0,
                height: 50.0,
            },
            PixelScale::new(1.0),
        ));
        assert!(!one_x.matches(
            Size {
                width: 100.0,
                height: 50.0,
            },
            PixelScale::new(2.0),
        ));

        let two_x = Bitmap::new(
            Size {
                width: 100.0,
                height: 50.0,
            },
            PixelScale::new(2.0),
            None,
        )
        .expect("2x bitmap");
        assert_eq!(
            (two_x.size, two_x.stride()),
            (PixelSize::new(200, 100), 800)
        );
        assert!(two_x.matches(
            Size {
                width: 100.0,
                height: 50.0,
            },
            PixelScale::new(2.0),
        ));
        assert!(!two_x.matches(
            Size {
                width: 100.0,
                height: 50.0,
            },
            PixelScale::new(1.0),
        ));
        assert_eq!(two_x.logical.width, 100.0);
        assert_eq!(two_x.logical.height, 50.0);
        assert!(two_x.drawing_context().is_some());
    }
}
