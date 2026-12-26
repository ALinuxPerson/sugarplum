//! CoreGraphics: bitmap contexts and drawing.

use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sugarplum_models::PixelScale;
use sugarplum_models::display::{BITMAP_INFO_ARGB8888, BYTES_PER_PIXEL};

use crate::cf;
use crate::darwin::{Raw, Rect};
use crate::late::late_bound;
use crate::shm::Pixels;
use objc2_core_foundation::{CFRetained, CGAffineTransform};
use objc2_core_graphics::{
    CGBitmapContextCreateWithData, CGBlendMode, CGColor, CGColorSpace, CGContext, CGPath,
    kCGColorSpaceSRGB,
};

late_bound! {
    context_set_base_ctm = c"CGContextSetBaseCTM": unsafe extern "C" fn(Raw, CGAffineTransform);
}

/// The reference a bitmap context holds on its pixels.
struct Lease {
    _pixels: Arc<Pixels>,
    returned: AtomicBool,
}

// CoreGraphics returns its backing reference when the context is destroyed.
unsafe extern "C-unwind" fn release_pixels(info: Raw, _: Raw) {
    // SAFETY: `info` came from `Arc::into_raw` and the lease outlives this call,
    // either through CoreGraphics' reference or the creator's own.
    let lease = unsafe { &*info.cast::<Lease>() };
    if !lease.returned.swap(true, Ordering::AcqRel) {
        // SAFETY: the flag makes this the one place that takes the reference back.
        drop(unsafe { Arc::from_raw(info.cast::<Lease>()) });
    }
}

/// The sRGB color space, falling back to device RGB.
fn rgb() -> Option<CFRetained<CGColorSpace>> {
    // SAFETY: the linked framework initializes its constant before use.
    CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
        .or_else(CGColorSpace::new_device_rgb)
}

/// A rectangle with round corners.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RoundedRect {
    pub(crate) rect: Rect,
    /// The radius of its corners, 0 for none.
    pub(crate) radius: f64,
}

/// A CoreGraphics bitmap context.
#[derive(Clone)]
pub struct Context(cf::Object);

impl Context {
    /// A premultiplied ARGB8888 context drawing into `pixels`, which it keeps
    /// alive until CoreGraphics destroys it.
    ///
    /// Returns `None` if `pixels` is smaller than `width * height` pixels or
    /// CoreGraphics rejects the request.
    pub fn bitmap(pixels: &Arc<Pixels>, width: usize, height: usize) -> Option<Self> {
        let stride = width.checked_mul(BYTES_PER_PIXEL as usize)?;
        if stride
            .checked_mul(height)
            .is_none_or(|bytes| bytes > pixels.len())
        {
            return None;
        }
        let lease = Arc::new(Lease {
            _pixels: pixels.clone(),
            returned: AtomicBool::new(false),
        });
        let info: Raw = Arc::into_raw(lease.clone()).cast_mut().cast();
        let space = rgb();
        // SAFETY: the buffer holds `height` rows of `stride` bytes, checked
        // above, and the lease keeps it alive until the release callback.
        let context = unsafe {
            CGBitmapContextCreateWithData(
                pixels.address().cast(),
                width,
                height,
                8,
                stride,
                space.as_deref(),
                BITMAP_INFO_ARGB8888,
                Some(release_pixels),
                info,
            )
        };
        let Some(context) = context else {
            // No context will own the callback now. On a failed Create call the
            // API may already have returned the lease synchronously.
            // SAFETY: `lease` keeps `info` valid, and the callback runs once.
            unsafe { release_pixels(info, null_mut()) };
            return None;
        };
        Some(Self(cf::Object::from_retained(context)))
    }

    pub(crate) fn graphics(&self) -> &CGContext {
        // SAFETY: only bitmap() constructs Context, retaining a CGContext for this borrow.
        unsafe { &*self.0.as_raw().cast::<CGContext>() }
    }

    /// Run `draw` between saving and restoring the graphics state.
    pub fn saved(&self, draw: impl FnOnce()) {
        let context = Some(self.graphics());
        CGContext::save_g_state(context);
        draw();
        CGContext::restore_g_state(context);
    }

    /// Draw clipped to `rect`, keeping the current coordinates.
    pub fn within(&self, rect: Rect, draw: impl FnOnce()) {
        self.saved(|| {
            CGContext::clip_to_rect(Some(self.graphics()), rect);
            draw();
        });
    }

    /// Draw clipped to `rect`, with its origin as the origin.
    pub fn clipped(&self, rect: Rect, draw: impl FnOnce()) {
        self.saved(|| {
            let context = Some(self.graphics());
            CGContext::clip_to_rect(context, rect);
            CGContext::translate_ctm(context, rect.origin.x, rect.origin.y);
            draw();
        });
    }

    /// Scale subsequent drawing on this context uniformly along both axes.
    pub fn scale(&self, factor: PixelScale) {
        let factor = factor.get();
        if factor.is_finite() && factor > 0.0 && (factor - 1.0).abs() > f64::EPSILON {
            CGContext::scale_ctm(Some(self.graphics()), factor, factor);
        }
    }

    /// Record a uniform backing scale in the context's base CTM for AppKit
    /// and QuartzCore.
    pub fn set_base_scale(&self, factor: PixelScale) {
        let factor = factor.get();
        if !(factor.is_finite() && factor > 0.0) {
            return;
        }
        let Ok(set_base_ctm) = context_set_base_ctm() else {
            return;
        };
        let transform = CGAffineTransform {
            a: factor,
            b: 0.0,
            c: 0.0,
            d: factor,
            tx: 0.0,
            ty: 0.0,
        };
        // SAFETY: `self.0` retains a valid CGContextRef for this borrow.
        unsafe { set_base_ctm(self.0.as_raw(), transform) };
    }

    /// Fill with `color` behind what is drawn already, inside every one of `clips`.
    pub(crate) fn fill_behind(&self, color: &CGColor, clips: &[RoundedRect]) {
        let context = Some(self.graphics());
        self.saved(|| {
            for &RoundedRect { rect, radius } in clips {
                // CoreGraphics aborts on a radius of more than half a side.
                let radius =
                    radius.clamp(0.0, rect.size.width.min(rect.size.height).max(0.0) / 2.0);
                // SAFETY: the transform may be null.
                let path =
                    unsafe { CGPath::with_rounded_rect(rect, radius, radius, std::ptr::null()) };
                CGContext::add_path(context, Some(&path));
                CGContext::clip(context);
            }
            CGContext::set_blend_mode(context, CGBlendMode::DestinationOver);
            CGContext::set_fill_color_with_color(context, Some(color));
            CGContext::fill_rect(context, CGContext::clip_bounding_box(context));
        });
    }

    /// Flush pending drawing to the bitmap.
    pub fn flush(&self) {
        CGContext::flush(Some(self.graphics()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_live_until_core_graphics_releases_the_context() {
        let pixels = Arc::new(Pixels::private(4 * 4 * 3));
        let weak = Arc::downgrade(&pixels);
        let context = Context::bitmap(&pixels, 4, 3).expect("bitmap context");
        // AppKit can keep the context after the window drops its pixels.
        let second = context.clone();
        drop((pixels, context));
        assert!(weak.upgrade().is_some());
        drop(second);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn a_context_never_outgrows_its_pixels() {
        let pixels = Arc::new(Pixels::private(4 * 4 * 3));
        for (width, height) in [(4, 4), (5, 3), (usize::MAX, 1)] {
            let context = Context::bitmap(&pixels, width, height);
            assert!(context.is_none(), "{width}x{height}");
        }
    }

    #[test]
    fn a_lease_is_returned_only_once() {
        let lease = Arc::new(Lease {
            _pixels: Arc::new(Pixels::private(16)),
            returned: AtomicBool::new(false),
        });
        let info: Raw = Arc::into_raw(lease.clone()).cast_mut().cast();
        // CoreGraphics may run the callback before a failed Create call
        // returns, after which the failure path runs it again.
        for _ in 0..2 {
            // SAFETY: `lease` keeps `info` valid.
            unsafe { release_pixels(info, null_mut()) };
        }
        assert_eq!(Arc::strong_count(&lease), 1);
    }

    #[test]
    fn scale_and_base_scale_apply_to_bitmap_drawing() {
        use crate::darwin::{Point, Size};

        late_bound! {
            context_get_base_ctm = c"CGContextGetBaseCTM": unsafe extern "C" fn(Raw) -> CGAffineTransform;
        }

        let pixels = Arc::new(Pixels::private(4 * 4 * 4));
        let context = Context::bitmap(&pixels, 4, 4).expect("bitmap context");
        context.scale(PixelScale::new(2.0));
        context.set_base_scale(PixelScale::new(2.0));

        let rect = Rect {
            origin: Point { x: 0.0, y: 0.0 },
            size: Size {
                width: 2.0,
                height: 2.0,
            },
        };
        let graphics = Some(context.graphics());
        CGContext::set_rgb_fill_color(graphics, 0.5, 0.5, 0.5, 1.0);
        CGContext::fill_rect(graphics, rect);
        context.flush();

        let mut bytes = Vec::new();
        pixels.write_to(&mut bytes).expect("pixels");
        let opaque = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] != 0)
            .count();
        assert_eq!(opaque, 16);

        let ctm = CGContext::ctm(Some(context.graphics()));
        assert_eq!((ctm.a, ctm.d), (2.0, 2.0));
        let get_base_ctm = context_get_base_ctm().expect("CGContextGetBaseCTM");
        // SAFETY: `context.0` retains a valid CGContextRef for this borrow.
        let base = unsafe { get_base_ctm(context.0.as_raw()) };
        assert_eq!((base.a, base.d), (2.0, 2.0));
    }
}
