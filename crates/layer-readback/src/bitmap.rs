//! QuartzCore readback and the pixel storage behind each window's bitmap context.

use std::fs::File;
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use sugarplum_models::display::{BYTES_PER_PIXEL, MAX_BACKING_SIDE};
use sugarplum_models::paths;
use sugarplum_models::{DesktopSize, Pid, PixelScale, PixelSize, Stride, WindowId};
use sugarplum_sys::coregraphics::Context;
use sugarplum_sys::quartzcore::{CaContext, Underlay};
use sugarplum_sys::shm::Pixels;

/// A window's bitmap context and the pixels it draws into.
#[derive(Clone)]
pub struct Bitmap {
    context: Context,
    pixels: Arc<Pixels>,
    /// The bitmap's size in backing pixels.
    pub size: PixelSize,
    /// Backing pixels per logical point.
    pub scale: PixelScale,
    /// Whether the log says already that a layer tree drawn here has holes and no panel to fill them with.
    holes_logged: Arc<AtomicBool>,
}

fn sanitize_scale(scale: PixelScale) -> PixelScale {
    if scale.get().is_finite() && scale.get() > 0.0 {
        scale
    } else {
        PixelScale::new(1.0)
    }
}

impl Bitmap {
    fn dimensions(size: DesktopSize, scale: PixelScale) -> PixelSize {
        let scale = sanitize_scale(scale).get();
        let bounded =
            |points: u32| ((f64::from(points) * scale).round() as u32).clamp(1, MAX_BACKING_SIDE);
        PixelSize::new(bounded(size.width), bounded(size.height))
    }

    /// A bitmap for logical `size` points at `scale` backing pixels per point,
    /// each side clamped to 1–`MAX_BACKING_SIDE` pixels. Its pixels are shared
    /// with WindowServer, or private if the shared file cannot be made.
    pub fn new(size: DesktopSize, scale: PixelScale, id: WindowId) -> Option<Self> {
        Self::with_pixels(size, scale, |bytes| {
            let path = paths::backing(Pid::current(), id).to_darling();
            paths::create_runtime_dirs(paths::runtime_dir().to_darling())
                .and_then(|()| Pixels::shared(path.as_ref(), bytes))
                .unwrap_or_else(|error| {
                    tracing::warn!(wid = id.0, %error, "shared backing unavailable");
                    Pixels::private(bytes)
                })
        })
    }

    /// A bitmap drawing into the pixels that `make` returns for a length in bytes.
    fn with_pixels(
        size: DesktopSize,
        scale: PixelScale,
        make: impl FnOnce(usize) -> Pixels,
    ) -> Option<Self> {
        let scale = sanitize_scale(scale);
        let size = Self::dimensions(size, scale);
        let (width, height) = (size.width as usize, size.height as usize);
        let pixels = Arc::new(make(width * height * BYTES_PER_PIXEL as usize));
        let context = Context::bitmap(&pixels, width, height)?;
        context.set_base_scale(scale);
        Some(Self {
            context,
            pixels,
            size,
            scale,
            holes_logged: Arc::default(),
        })
    }

    /// Whether the bitmap already has the pixel dimensions and scale `(size, scale)` asks for.
    pub fn matches(&self, size: DesktopSize, scale: PixelScale) -> bool {
        let scale = sanitize_scale(scale);
        self.size == Self::dimensions(size, scale)
            && (self.scale.get() - scale.get()).abs() < f64::EPSILON
    }

    /// Bytes per row.
    pub const fn stride(&self) -> Stride {
        Stride::packed(self.size.width)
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

    /// Clear the bitmap and draw the layer tree of `context`, the context of window `id`, if it has one. The holes
    /// `renderInContext:` leaves in a menu's panel are filled in ([`Layer::underlay`](sugarplum_sys::quartzcore::Layer::underlay)).
    pub fn render(&self, context: &CaContext, id: WindowId) {
        self.pixels.clear();
        let Some(layer) = context.layer() else {
            return;
        };
        self.context.saved(|| {
            self.context.scale(self.scale);
            layer.render_in(&self.context);
            match layer.underlay() {
                Underlay::NotNeeded => {}
                Underlay::Panel(panel) => panel.fill_behind(&self.context),
                Underlay::Missing => {
                    if !self.holes_logged.swap(true, Ordering::Relaxed) {
                        tracing::debug!(
                            wid = id.0,
                            "a plusD layer has no solid panel below it: its holes stay"
                        );
                    }
                }
            }
        });
        self.context.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retina_bitmap_sizes_and_matches_by_scale() {
        let bitmap = |scale| {
            let size = DesktopSize::new(100, 50);
            Bitmap::with_pixels(size, PixelScale::new(scale), Pixels::private).expect("bitmap")
        };
        let one_x = bitmap(1.0);
        assert_eq!(
            (one_x.size, one_x.stride()),
            (PixelSize::new(100, 50), Stride(400))
        );
        assert!(one_x.matches(DesktopSize::new(100, 50), PixelScale::new(1.0),));
        assert!(!one_x.matches(DesktopSize::new(100, 50), PixelScale::new(2.0),));

        let two_x = bitmap(2.0);
        assert_eq!(
            (two_x.size, two_x.stride()),
            (PixelSize::new(200, 100), Stride(800))
        );
        assert!(two_x.matches(DesktopSize::new(100, 50), PixelScale::new(2.0),));
        assert!(!two_x.matches(DesktopSize::new(100, 50), PixelScale::new(1.0),));
    }
}
