//! The pixels of a window: the frames an app draws, and the resolution it draws them at.

use sugarplum_models::display::backing_size;
use sugarplum_models::{BufferGeneration, FrameNumber, PixelScale, PixelSize, Stride};

use crate::mach::Outgoing;
use crate::{Backings, WindowKey, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Take a frame an app drew into its buffer file: `size` pixels, with `stride` bytes per row or packed for 0. The file is
    /// another one than before if its `generation` is another. `frame` is the app's own number, for the log. Returns whether
    /// the screen changed: nothing does if the frame does not fit the window as it is now.
    pub(crate) fn flush_window(
        &mut self,
        key: WindowKey,
        size: PixelSize,
        stride: Stride,
        generation: BufferGeneration,
        frame: FrameNumber,
    ) -> bool {
        let (pid, wid) = key;
        let display = self.display();
        let Some(win) = self.windows.get_mut(key) else {
            return false;
        };
        // Geometry comes from create, move and shape requests. A
        // frame produced before a resize or resolution switch cannot
        // replace the backing with the wrong dimensions.
        if win.rect.size.is_empty() || size.is_empty() {
            return false;
        }
        let window_scale = display.window_scale(win.resolution);
        let expected = backing_size(win.rect.size, window_scale);
        if size != expected {
            return false;
        }
        let min_stride = Stride::packed(size.width);
        let max_stride = sugarplum_models::display::max_stride(size.width);
        let effective_stride = if stride.0 > 0 { stride } else { min_stride };
        if effective_stride > max_stride {
            return false;
        }
        if effective_stride < min_stride {
            return false;
        }
        if win.backing_size != size || win.generation != generation {
            self.backings.unmap(key);
        }
        win.generation = generation;
        win.take_frame(size, effective_stride);
        self.backings.map(key);
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            pos = %format_args!("({},{})", win.rect.origin.x, win.rect.origin.y),
            size = %format_args!("{}x{}", win.rect.size.width, win.rect.size.height),
            backing = %format_args!("{}x{}", size.width, size.height),
            stride = %win.stride,
            seq = frame.0,
            "window flushed"
        );
        true
    }

    /// Keep whole rows of a window's `size` pixels, from row `first_row` ([`Backings::store`]), and take what is kept as
    /// its next frame. Returns whether the screen changed: not if there is no such window.
    pub(crate) fn store_frame(
        &mut self,
        key: WindowKey,
        size: PixelSize,
        first_row: u32,
        rows: &[u8],
    ) -> bool {
        let Some(win) = self.windows.get_mut(key) else {
            return false;
        };
        win.take_frame(size, Stride::packed(size.width));
        self.backings.store(key, size, first_row, rows);
        true
    }

    /// Set a window's resolution, which drops pixels of another size.
    pub(crate) fn set_window_resolution(
        &mut self,
        key: WindowKey,
        resolution: PixelScale,
        fx: &mut Outgoing,
    ) {
        let display = self.display();
        if resolution.get().is_finite()
            && resolution.get() > 0.0
            && let Some(win) = self.windows.get_mut(key)
            && (win.resolution.get() - resolution.get()).abs() > f64::EPSILON
        {
            let pixels_before = win.pixel_size();
            win.resolution = resolution;
            // A late resolution notification can describe the already
            // presented Dock. Its observer skips identical frames.
            if win.backing_size != backing_size(win.rect.size, display.window_scale(resolution)) {
                win.backing_size = PixelSize::default();
                self.backings.unmap(key);
            }
            self.report_new_size(key, pixels_before, fx);
        }
    }
}
