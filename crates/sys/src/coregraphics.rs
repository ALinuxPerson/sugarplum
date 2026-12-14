//! Late-bound CoreGraphics: bitmap contexts, drawing, regions and event constants.

use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use num_enum::{FromPrimitive, IntoPrimitive};
use sugarplum_models::display::{BITMAP_INFO_ARGB8888, BYTES_PER_PIXEL};

use crate::Unavailable;
use crate::cf;
use crate::darwin::{Raw, Rect};
use crate::late::late_bound;
use crate::shm::Pixels;

#[cfg(feature = "link-frameworks")]
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {}

type Release = unsafe extern "C" fn(Raw, Raw);

late_bound! {
    bitmap_create = c"CGBitmapContextCreateWithData":
        unsafe extern "C" fn(Raw, usize, usize, usize, usize, Raw, u32, Release, Raw) -> Raw;
    space_with_name = c"CGColorSpaceCreateWithName": unsafe extern "C" fn(Raw) -> Raw;
    space_device_rgb = c"CGColorSpaceCreateDeviceRGB": unsafe extern "C" fn() -> Raw;
    save_state = c"CGContextSaveGState": unsafe extern "C" fn(Raw);
    restore_state = c"CGContextRestoreGState": unsafe extern "C" fn(Raw);
    set_blend_mode = c"CGContextSetBlendMode": unsafe extern "C" fn(Raw, i32);
    set_fill_color = c"CGContextSetRGBFillColor": unsafe extern "C" fn(Raw, f64, f64, f64, f64);
    fill_rect = c"CGContextFillRect": unsafe extern "C" fn(Raw, Rect);
    clip_to_rect = c"CGContextClipToRect": unsafe extern "C" fn(Raw, Rect);
    translate = c"CGContextTranslateCTM": unsafe extern "C" fn(Raw, f64, f64);
    flush = c"CGContextFlush": unsafe extern "C" fn(Raw);
    region_bounds_get = c"CGSGetRegionBounds": unsafe extern "C" fn(Raw, *mut Rect) -> i32;
}

/// The reference a bitmap context holds on its pixels.
struct Lease {
    _pixels: Arc<Pixels>,
    returned: AtomicBool,
}

// CoreGraphics returns its backing reference when the context is destroyed.
unsafe extern "C" fn release_pixels(info: Raw, _: Raw) {
    // SAFETY: `info` came from `Arc::into_raw` and the lease outlives this call,
    // either through CoreGraphics' reference or the creator's own.
    let lease = unsafe { &*info.cast::<Lease>() };
    if !lease.returned.swap(true, Ordering::AcqRel) {
        // SAFETY: the flag makes this the one place that takes the reference back.
        drop(unsafe { Arc::from_raw(info.cast::<Lease>()) });
    }
}

/// The sRGB color space, or device RGB where that is missing.
///
/// # Errors
/// If CoreGraphics is not loaded.
pub fn color_space() -> Result<Option<cf::Object>, Unavailable> {
    let name = cf::string("kCGColorSpaceSRGB");
    if let Ok(with_name) = space_with_name() {
        // SAFETY: the argument is a live CFString.
        let space = unsafe { with_name(name.as_raw()) };
        // SAFETY: a Create function returns null or a +1 reference.
        if let Some(space) = unsafe { cf::Object::from_owned(space) } {
            return Ok(Some(space));
        }
    }
    let device_rgb = space_device_rgb()?;
    // SAFETY: takes no arguments.
    let space = unsafe { device_rgb() };
    // SAFETY: a Create function returns null or a +1 reference.
    Ok(unsafe { cf::Object::from_owned(space) })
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
    ///
    /// # Errors
    /// If CoreGraphics is not loaded.
    pub fn bitmap(
        pixels: &Arc<Pixels>,
        width: usize,
        height: usize,
    ) -> Result<Option<Self>, Unavailable> {
        let create = bitmap_create()?;
        let Some(stride) = width.checked_mul(BYTES_PER_PIXEL as usize) else {
            return Ok(None);
        };
        if stride
            .checked_mul(height)
            .is_none_or(|bytes| bytes > pixels.len())
        {
            return Ok(None);
        }
        let lease = Arc::new(Lease {
            _pixels: pixels.clone(),
            returned: AtomicBool::new(false),
        });
        let info: Raw = Arc::into_raw(lease.clone()).cast_mut().cast();
        let space = color_space()?;
        let space = space.as_ref().map_or(null_mut(), cf::Object::as_raw);
        // SAFETY: the buffer holds `height` rows of `stride` bytes, checked
        // above, and the lease keeps it alive until the release callback.
        let context = unsafe {
            create(
                pixels.address().cast(),
                width,
                height,
                8,
                stride,
                space,
                BITMAP_INFO_ARGB8888,
                release_pixels,
                info,
            )
        };
        // SAFETY: a Create function returns null or a +1 reference.
        let Some(context) = (unsafe { cf::Object::from_owned(context) }) else {
            // No context will own the callback now. On a failed Create call the
            // API may already have returned the lease synchronously.
            // SAFETY: `lease` keeps `info` valid, and the callback runs once.
            unsafe { release_pixels(info, null_mut()) };
            return Ok(None);
        };
        Ok(Some(Self(context)))
    }

    /// The context as a CF object.
    pub const fn object(&self) -> &cf::Object {
        &self.0
    }

    pub(crate) fn raw(&self) -> Raw {
        self.0.as_raw()
    }

    /// Run `draw` between saving and restoring the graphics state.
    ///
    /// # Errors
    /// If CoreGraphics is not loaded, in which case `draw` does not run.
    pub fn saved(&self, draw: impl FnOnce()) -> Result<(), Unavailable> {
        let (save, restore) = (save_state()?, restore_state()?);
        // SAFETY: the context is live.
        unsafe { save(self.raw()) };
        draw();
        // SAFETY: the context is live, and this matches the save above.
        unsafe { restore(self.raw()) };
        Ok(())
    }

    /// Run `draw` clipped to `rect` with the origin moved to the rect's origin,
    /// then restore the graphics state.
    ///
    /// # Errors
    /// If CoreGraphics is not loaded, in which case `draw` does not run.
    pub fn clipped(&self, rect: Rect, draw: impl FnOnce()) -> Result<(), Unavailable> {
        let (clip, shift) = (clip_to_rect()?, translate()?);
        self.saved(|| {
            // SAFETY: the context is live.
            unsafe { clip(self.raw(), rect) };
            // SAFETY: the context is live.
            unsafe { shift(self.raw(), rect.origin.x, rect.origin.y) };
            draw();
        })
    }

    /// Fill `rect` with an opaque gray behind what is already drawn. This leaves
    /// the blend mode changed, so call it inside [`Context::saved`].
    ///
    /// # Errors
    /// If CoreGraphics is not loaded.
    pub fn fill_behind(&self, rect: Rect, gray: f64) -> Result<(), Unavailable> {
        const DESTINATION_OVER: i32 = 21;
        let (blend, color, fill) = (set_blend_mode()?, set_fill_color()?, fill_rect()?);
        // SAFETY: the context is live.
        unsafe { blend(self.raw(), DESTINATION_OVER) };
        // SAFETY: the context is live.
        unsafe { color(self.raw(), gray, gray, gray, 1.0) };
        // SAFETY: the context is live.
        unsafe { fill(self.raw(), rect) };
        Ok(())
    }

    /// Flush pending drawing to the bitmap.
    ///
    /// # Errors
    /// If CoreGraphics is not loaded.
    pub fn flush(&self) -> Result<(), Unavailable> {
        let flush = flush()?;
        // SAFETY: the context is live.
        unsafe { flush(self.raw()) };
        Ok(())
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
        let context = Context::bitmap(&pixels, 4, 3)
            .expect("CoreGraphics")
            .expect("bitmap context");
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
            let context = Context::bitmap(&pixels, width, height).expect("CoreGraphics");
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
