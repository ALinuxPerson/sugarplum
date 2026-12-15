//! CoreGraphics: bitmap contexts, drawing, regions and event constants.

use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use num_enum::{FromPrimitive, IntoPrimitive};
use sugarplum_models::display::{BITMAP_INFO_ARGB8888, BYTES_PER_PIXEL};

use crate::cf;
use crate::darwin::{Raw, Rect};
use crate::late::late_bound;
use crate::shm::Pixels;
use objc2_core_foundation::CFRetained;
pub use objc2_core_graphics::CGEventFlags;
use objc2_core_graphics::{
    CGBitmapContextCreateWithData, CGBlendMode, CGColorSpace, CGContext, kCGColorSpaceSRGB,
};

late_bound! {
    region_bounds_get = c"CGSGetRegionBounds": unsafe extern "C" fn(Raw, *mut Rect) -> i32;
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

fn rgb() -> Option<CFRetained<CGColorSpace>> {
    // SAFETY: the linked framework initializes its constant before use.
    CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
        .or_else(CGColorSpace::new_device_rgb)
}

/// The sRGB color space, falling back to device RGB.
pub fn color_space() -> Option<cf::Object> {
    rgb().map(cf::Object::from_retained)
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

    /// The context as a CF object.
    pub const fn object(&self) -> &cf::Object {
        &self.0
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

    /// Draw in the clipped rectangle's local coordinates.
    pub fn clipped(&self, rect: Rect, draw: impl FnOnce()) {
        self.saved(|| {
            let context = Some(self.graphics());
            CGContext::clip_to_rect(context, rect);
            CGContext::translate_ctm(context, rect.origin.x, rect.origin.y);
            draw();
        });
    }

    /// Fill behind existing content. Call inside [`Context::saved`] to restore the blend mode.
    pub fn fill_behind(&self, rect: Rect, gray: f64) {
        let context = Some(self.graphics());
        CGContext::set_blend_mode(context, CGBlendMode::DestinationOver);
        CGContext::set_rgb_fill_color(context, gray, gray, gray, 1.0);
        CGContext::fill_rect(context, rect);
    }

    /// Flush pending drawing to the bitmap.
    pub fn flush(&self) {
        CGContext::flush(Some(self.graphics()));
    }
}

/// The bounds of a CoreGraphics region, or `None` for null or an empty region.
///
/// # Safety
/// `region` must be null or a live CoreGraphics region.
pub unsafe fn region_bounds(region: Raw) -> Option<Rect> {
    if region.is_null() {
        return None;
    }
    let get_bounds = region_bounds_get().ok()?;
    let mut rect = Rect::default();
    // SAFETY: the caller guarantees the region, and `rect` is a valid out pointer.
    let status = unsafe { get_bounds(region, &mut rect) };
    (status == 0 && rect.size.width >= 1.0 && rect.size.height >= 1.0).then_some(rect)
}

/// `CGEventType`, which `NSEventType` shares for these values.
#[derive(Clone, Copy, Debug, Eq, PartialEq, FromPrimitive, IntoPrimitive)]
#[repr(u32)]
pub enum EventKind {
    /// No event.
    Null = 0,
    /// The left button went down.
    LeftMouseDown = 1,
    /// The left button went up.
    LeftMouseUp = 2,
    /// The right button went down.
    RightMouseDown = 3,
    /// The right button went up.
    RightMouseUp = 4,
    /// The pointer moved with no button held.
    MouseMoved = 5,
    /// The pointer moved with the left button held.
    LeftMouseDragged = 6,
    /// The pointer moved with the right button held.
    RightMouseDragged = 7,
    /// A key went down.
    KeyDown = 10,
    /// A key went up.
    KeyUp = 11,
    /// A modifier key changed.
    FlagsChanged = 12,
    /// Another button went down.
    OtherMouseDown = 25,
    /// Another button went up.
    OtherMouseUp = 26,
    /// The pointer moved with another button held.
    OtherMouseDragged = 27,
    /// Any other type a client created an event with.
    #[num_enum(catch_all)]
    Other(u32),
}

/// The `CGEventField` numbers SkyLight fills in. The last four are private.
#[derive(Clone, Copy, Debug, Eq, PartialEq, IntoPrimitive)]
#[repr(u32)]
pub enum EventField {
    /// `kCGMouseEventNumber`.
    MouseNumber = 0,
    /// `kCGMouseEventClickState`.
    ClickCount = 1,
    /// `kCGMouseEventPressure`.
    Pressure = 2,
    /// `kCGMouseEventButtonNumber`.
    ButtonNumber = 3,
    /// `kCGKeyboardEventAutorepeat`.
    Autorepeat = 8,
    /// `kCGKeyboardEventKeycode`.
    Keycode = 9,
    /// `kCGKeyboardEventKeyboardType`.
    KeyboardType = 10,
    /// `kCGEventTargetUnixProcessID`.
    TargetPid = 40,
    /// The window the event belongs to.
    Window = 51,
    /// The first character of a key event if it is ASCII, or 0.
    AsciiCharacter = 77,
    /// `kCGMouseEventWindowUnderMousePointer`.
    WindowUnderPointer = 91,
    /// `kCGMouseEventWindowUnderMousePointerThatCanHandleThisEvent`.
    HandlingWindowUnderPointer = 92,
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
    fn unknown_event_types_keep_their_number() {
        assert_eq!(EventKind::from(10), EventKind::KeyDown);
        assert_eq!(u32::from(EventKind::from(99)), 99);
    }
}
