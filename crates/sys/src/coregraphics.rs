//! CoreGraphics: bitmap contexts, drawing, regions and event constants.

use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use num_enum::{FromPrimitive, IntoPrimitive};
use sugarplum_models::PixelScale;
use sugarplum_models::display::{BITMAP_INFO_ARGB8888, BYTES_PER_PIXEL};

use crate::cf;
use crate::darwin::{Raw, Rect};
use crate::late::{late_bound, late_constant};
use crate::shm::Pixels;
use objc2_core_foundation::{CFRetained, CGAffineTransform};
pub use objc2_core_graphics::CGEventFlags;
use objc2_core_graphics::{
    CGBitmapContextCreateWithData, CGBlendMode, CGColorSpace, CGContext, kCGColorSpaceSRGB,
};

late_bound! {
    region_bounds_get = c"CGSGetRegionBounds": unsafe extern "C" fn(Raw, *mut Rect) -> i32;
    region_enumerator = c"CGSRegionEnumerator": unsafe extern "C" fn(Raw) -> Raw;
    region_next_rect = c"CGSNextRect": unsafe extern "C" fn(Raw) -> *const Rect;
    region_enumerator_release = c"CGSReleaseRegionEnumerator": unsafe extern "C" fn(Raw);
    context_set_base_ctm = c"CGContextSetBaseCTM": unsafe extern "C" fn(Raw, CGAffineTransform);
    bitmap_delegate_create = c"CGBitmapContextDelegateCreateWithDictionary": unsafe extern "C" fn(
        Raw,
        usize,
        usize,
        usize,
        usize,
        usize,
        Raw,
        u32,
        f64,
        f64,
        Raw,
    ) -> Raw;
    context_set_delegate = c"CGContextSetDelegate": unsafe extern "C" fn(Raw, Raw);
    context_delegate_release = c"CGContextDelegateRelease": unsafe extern "C" fn(Raw);
}

late_constant! {
    device_scale_key = c"kCGContextDeviceScale";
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

/// The sRGB color space, or `None` if CoreGraphics does not have it.
pub(crate) fn srgb() -> Option<CFRetained<CGColorSpace>> {
    // SAFETY: the linked framework initializes its constant before use.
    CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
}

fn rgb() -> Option<CFRetained<CGColorSpace>> {
    srgb().or_else(CGColorSpace::new_device_rgb)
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

    /// A premultiplied ARGB8888 bitmap context drawing into `pixels` whose
    /// `kCGContextDeviceScale` delegate preserves `scale` across `CGContextResetCTM`.
    ///
    /// Falls back to CTM + BaseCTM scaling if the CoreGraphics delegate symbols
    /// are unavailable.
    pub fn bitmap_with_device_scale(
        pixels: &Arc<Pixels>,
        width: usize,
        height: usize,
        scale: PixelScale,
    ) -> Option<Self> {
        let context = Self::bitmap(pixels, width, height)?;
        if scale.get().is_finite()
            && scale.get() > 0.0
            && (scale.get() - 1.0).abs() > f64::EPSILON
            && !context.attach_device_scale_delegate(pixels, width, height, scale)
        {
            context.scale(scale);
            context.set_base_scale(scale);
        }
        Some(context)
    }

    fn attach_device_scale_delegate(
        &self,
        pixels: &Arc<Pixels>,
        width: usize,
        height: usize,
        scale: PixelScale,
    ) -> bool {
        let Ok(create_delegate) = bitmap_delegate_create() else {
            return false;
        };
        let Ok(set_delegate) = context_set_delegate() else {
            return false;
        };
        let Ok(release_delegate) = context_delegate_release() else {
            return false;
        };
        let Ok(key_raw) = device_scale_key() else {
            return false;
        };
        // SAFETY: `device_scale_key` resolves CoreGraphics' constant `kCGContextDeviceScale` CFString.
        let Some(key) = (unsafe { cf::Object::retain(key_raw) }) else {
            return false;
        };
        let value = cf::number_f64(scale.get());
        let options = cf::dictionary(&[(&key, &value)]);
        let space = color_space();
        let space_raw = space.as_ref().map_or(null_mut(), cf::Object::as_raw);
        let Some(stride) = width.checked_mul(BYTES_PER_PIXEL as usize) else {
            return false;
        };
        // SAFETY: `Self::bitmap` verified `pixels` holds `height` rows of `stride` bytes,
        // and `space_raw` and `options` stay live across this call.
        let delegate = unsafe {
            create_delegate(
                pixels.address().cast(),
                width,
                height,
                8,
                (BYTES_PER_PIXEL as usize) * 8,
                stride,
                space_raw,
                BITMAP_INFO_ARGB8888,
                72.0,
                72.0,
                options.as_raw(),
            )
        };
        if delegate.is_null() {
            return false;
        }
        // SAFETY: `self.0` is a live CGContext and `delegate` is a non-null CGContextDelegate.
        unsafe { set_delegate(self.0.as_raw(), delegate) };
        // SAFETY: `set_delegate` retained `delegate`; drop creation ownership here.
        unsafe { release_delegate(delegate) };
        true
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

    /// Draw clipped to `rect`, keeping the current coordinates.
    pub fn within(&self, rect: Rect, draw: impl FnOnce()) {
        self.saved(|| {
            CGContext::clip_to_rect(Some(self.graphics()), rect);
            draw();
        });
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

/// An iterator over the rectangles of a CoreGraphics region.
///
/// Releases the underlying `CGSRegionEnumerator` when dropped.
pub struct RegionRects {
    enumerator: Raw,
    next: unsafe extern "C" fn(Raw) -> *const Rect,
    release: unsafe extern "C" fn(Raw),
}

impl RegionRects {
    /// The rectangles of `region`. `None` if CoreGraphics does not export the
    /// enumerator, or `region` is null.
    ///
    /// # Safety
    /// `region` must be null or a live CoreGraphics region.
    pub unsafe fn new(region: Raw) -> Option<Self> {
        if region.is_null() {
            return None;
        }
        let (create, next, release) = (
            region_enumerator().ok()?,
            region_next_rect().ok()?,
            region_enumerator_release().ok()?,
        );
        // SAFETY: the caller guarantees the region.
        let enumerator = unsafe { create(region) };
        (!enumerator.is_null()).then_some(Self {
            enumerator,
            next,
            release,
        })
    }
}

impl Iterator for RegionRects {
    type Item = Rect;

    fn next(&mut self) -> Option<Rect> {
        // SAFETY: `enumerator` is live until `drop`.
        let rect = unsafe { (self.next)(self.enumerator) };
        // SAFETY: a non-null result points to a rectangle that lives until the next call.
        unsafe { rect.as_ref() }.copied()
    }
}

impl Drop for RegionRects {
    fn drop(&mut self) {
        // SAFETY: `enumerator` came from `CGSRegionEnumerator` and is not used again.
        unsafe { (self.release)(self.enumerator) };
    }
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
    /// The pointer entered a background event shape.
    MouseEntered = 8,
    /// The pointer left a background event shape.
    MouseExited = 9,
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

/// The `CGEventField` numbers SkyLight fills in. The fields from 52 on are private.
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
    /// The connection that owns the window in [`EventField::Window`], as observed on macOS Big
    /// Sur. For the menu bar window it is the receiving app's own connection.
    WindowOwner = 52,
    /// On key down and key up: 252, as Big Sur 20G1443 delivers. Not on flags-changed events.
    KeyConstant252 = 76,
    /// On key down and key up: the character with all modifiers applied (Control-A is 1, Option-A
    /// is 229, Option-E is 180, the dead key's own character), if it is one UTF-16 unit below 256.
    /// Observed on Big Sur 20G1443; AppKit reads it on key up. Anything else is stored as 0, which
    /// has not been observed.
    KeyCharacter = 77,
    /// On key down and key up: the character with only Shift applied (`a` is 97 with Control,
    /// Option or Command and 65 with Shift), under the same rule as [`EventField::KeyCharacter`].
    /// Observed on Big Sur 20G1443; AppKit reads it on key down. Caps Lock was not observed to
    /// change it, so SkyLight ignores it here.
    KeyCharacterShiftOnly = 78,
    /// On key down only: 10, as Big Sur 20G1443 delivers.
    KeyDownConstant10 = 80,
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
        context.saved(|| context.fill_behind(rect, 0.5));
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

    #[test]
    fn device_scale_bitmap_survives_reset_ctm_and_releases_pixels() {
        use crate::darwin::{Point, Size};

        late_bound! {
            context_reset_ctm = c"CGContextResetCTM": unsafe extern "C" fn(Raw);
            context_reset_clip = c"CGContextResetClip": unsafe extern "C" fn(Raw);
            context_user_to_device = c"CGContextGetUserSpaceToDeviceSpaceTransform":
                unsafe extern "C" fn(Raw) -> CGAffineTransform;
        }

        let pixels = Arc::new(Pixels::private(8 * 8 * 4));
        let weak = Arc::downgrade(&pixels);
        let context = Context::bitmap_with_device_scale(&pixels, 8, 8, PixelScale::new(2.0))
            .expect("device-scale bitmap context");
        drop(pixels);
        assert!(weak.upgrade().is_some());

        // Simulate HIToolbox `WindowData::ResetCGContext`: ResetCTM + ResetClip +
        // top-left flip in 4x4 pt logical space.
        let reset_ctm = context_reset_ctm().expect("CGContextResetCTM");
        let reset_clip = context_reset_clip().expect("CGContextResetClip");
        // SAFETY: `context.0` retains a valid CGContextRef for these calls.
        unsafe { reset_ctm(context.0.as_raw()) };
        // SAFETY: `context.0` retains a valid CGContextRef for this call.
        unsafe { reset_clip(context.0.as_raw()) };

        let cg = Some(context.graphics());
        CGContext::translate_ctm(cg, 0.0, 4.0);
        CGContext::scale_ctm(cg, 1.0, -1.0);
        CGContext::clip_to_rect(
            cg,
            Rect {
                origin: Point { x: 1.0, y: 1.0 },
                size: Size {
                    width: 2.0,
                    height: 1.0,
                },
            },
        );
        CGContext::set_rgb_fill_color(cg, 1.0, 0.0, 0.0, 1.0);
        CGContext::fill_rect(
            cg,
            Rect {
                origin: Point { x: 0.0, y: 0.0 },
                size: Size {
                    width: 4.0,
                    height: 4.0,
                },
            },
        );
        context.flush();

        let get_u2d =
            context_user_to_device().expect("CGContextGetUserSpaceToDeviceSpaceTransform");
        // SAFETY: `context.0` retains a valid CGContextRef for this borrow.
        let u2d = unsafe { get_u2d(context.0.as_raw()) };
        assert_eq!((u2d.a, u2d.d), (2.0, 2.0));

        let mut bytes = Vec::new();
        weak.upgrade()
            .expect("live pixels")
            .write_to(&mut bytes)
            .expect("pixels");
        for y in 0..8 {
            for x in 0..8 {
                let alpha = bytes[(y * 8 + x) * 4 + 3];
                let expected = if (2..6).contains(&x) && (2..4).contains(&y) {
                    255
                } else {
                    0
                };
                assert_eq!(alpha, expected, "pixel ({x}, {y})");
            }
        }

        drop(context);
        assert!(weak.upgrade().is_none());
    }
}
