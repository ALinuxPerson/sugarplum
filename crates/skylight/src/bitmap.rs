//! QuartzCore readback and the pixel storage retained by each bitmap context.

use a4d_sys::darwin::{Point, Rect, Size};
use a4d_sys::{cf, darwin::Raw, objc::Object};
use memmap2::{MmapMut, MmapOptions};
use objc2::encode::{Encoding, RefEncode};
use objc2::msg_send;
use objc2::runtime::AnyObject;
use std::cell::UnsafeCell;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use sugarplum_models::display::{BITMAP_INFO_ARGB8888, BYTES_PER_PIXEL};
use sugarplum_models::paths;
use sugarplum_models::{Pid, WindowId};

// CoreGraphics draws into a private heap buffer while the compositor reads the
// shared mapping. Completed non-empty frames are copied into `shared` on publish.
struct Pixels {
    _draw: Box<[UnsafeCell<u32>]>,
    shared: Option<UnsafeCell<MmapMut>>,
    address: *mut u8,
    bytes: usize,
}

// The allocation is stable. Pixel reads and writes are externally synchronized
// by the render path and the bitmap's AppKit owner. No pixel references escape.
#[allow(unsafe_code)]
unsafe impl Send for Pixels {}
#[allow(unsafe_code)]
unsafe impl Sync for Pixels {}

static FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

impl Pixels {
    fn draw_buffer(bytes: usize) -> (Box<[UnsafeCell<u32>]>, *mut u8) {
        debug_assert_eq!(bytes % 4, 0);
        let draw: Box<[_]> = (0..bytes / 4).map(|_| UnsafeCell::new(0u32)).collect();
        let address = draw.as_ptr().cast_mut().cast();
        (draw, address)
    }

    #[allow(unsafe_code)]
    fn shared(path: &Path, bytes: usize) -> io::Result<Self> {
        let sequence = FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let staging = path.with_extension(format!("shm.{sequence}.tmp"));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o666)
            .open(&staging)?;
        let result = (|| {
            file.set_permissions(std::fs::Permissions::from_mode(0o666))?;
            file.set_len(bytes as u64)?;
            // A new inode per resize keeps older mappings valid until their
            // graphics contexts and the compositor release them.
            let mapping = unsafe { MmapOptions::new().len(bytes).map_mut(&file) }?;
            std::fs::rename(&staging, path)?;
            let (draw, address) = Self::draw_buffer(bytes);
            Ok(Self {
                _draw: draw,
                shared: Some(UnsafeCell::new(mapping)),
                address,
                bytes,
            })
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(staging);
        }
        result
    }

    fn new(id: Option<WindowId>, bytes: usize) -> Self {
        if let Some(id) = id {
            let path = paths::backing(Pid::current(), id).to_darling();
            let shared = paths::create_runtime_dirs(paths::runtime_dir().to_darling())
                .and_then(|()| Self::shared(path.as_ref(), bytes));
            match shared {
                Ok(pixels) => return pixels,
                Err(error) => tracing::warn!(wid = id.0, %error, "shared backing unavailable"),
            }
        }
        let (draw, address) = Self::draw_buffer(bytes);
        Self {
            _draw: draw,
            shared: None,
            address,
            bytes,
        }
    }

    #[allow(unsafe_code)]
    fn clear(&self) {
        // The render lock prevents overlapping readback work on this backing.
        unsafe { self.address.write_bytes(0, self.bytes) };
    }

    /// FNV-1a over the pixels as 64-bit words (the size is a multiple of 4 bytes,
    /// so a trailing 32-bit word is folded in separately).
    #[allow(unsafe_code)]
    fn digest(&self) -> u64 {
        const PRIME: u64 = 0x0000_0100_0000_01b3;
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let words = self.bytes / 8;
        // Same raw volatile reads as `publish`: CoreGraphics owns these bytes.
        for i in 0..words {
            let word = unsafe { self.address.cast::<u64>().add(i).read_unaligned() };
            hash = (hash ^ word).wrapping_mul(PRIME);
        }
        if !self.bytes.is_multiple_of(8) {
            let tail = unsafe { self.address.cast::<u32>().add(self.bytes / 4 - 1).read() };
            hash = (hash ^ u64::from(tail)).wrapping_mul(PRIME);
        }
        hash
    }

    #[allow(unsafe_code)]
    fn publish(&self, id: WindowId, width: usize, height: usize) -> bool {
        // Read the pixel storage through raw pointers. CoreGraphics has completed
        // this pass before it is announced to the compositor.
        let painted = (0..self.bytes / 4)
            .any(|i| unsafe { self.address.cast::<u32>().add(i).read_volatile() != 0 });
        if !painted {
            return false;
        }
        if let Some(mapping) = &self.shared {
            let map = unsafe { &mut *mapping.get() };
            let len = self.bytes.min(map.len());
            unsafe { std::ptr::copy_nonoverlapping(self.address, map.as_mut_ptr(), len) };
            if let Err(error) = map.flush() {
                tracing::debug!(wid = id.0, %error, "backing flush failed");
            }
        }
        if tracing::enabled!(tracing::Level::DEBUG) {
            let _ = (|| -> io::Result<()> {
                let mut dump = File::create(paths::dump(id).to_darling())?;
                dump.write_all(&(width as u32).to_le_bytes())?;
                dump.write_all(&(height as u32).to_le_bytes())?;
                dump.write_all(unsafe { std::slice::from_raw_parts(self.address, self.bytes) })
            })();
        }
        true
    }
}

struct Lease {
    _pixels: Arc<Pixels>,
    returned: AtomicBool,
}

// CoreGraphics returns its backing reference when the context is destroyed.
#[allow(unsafe_code)]
unsafe extern "C" fn release_pixels(info: Raw, _: Raw) {
    let lease = unsafe { &*info.cast::<Lease>() };
    if !lease.returned.swap(true, Ordering::AcqRel) {
        drop(unsafe { Arc::from_raw(info.cast::<Lease>()) });
    }
}

#[derive(Clone)]
pub struct Bitmap {
    pub context: cf::Object,
    pixels: Arc<Pixels>,
    pub width: usize,
    pub height: usize,
}

impl Bitmap {
    fn dimensions(size: Size) -> (usize, usize) {
        let bounded = |value: f64| (value as usize).clamp(1, 4096);
        (bounded(size.width), bounded(size.height))
    }

    #[allow(unsafe_code)]
    pub fn new(size: Size, id: Option<WindowId>) -> Option<Self> {
        type Create = unsafe extern "C" fn(
            Raw,
            usize,
            usize,
            usize,
            usize,
            Raw,
            u32,
            unsafe extern "C" fn(Raw, Raw),
            Raw,
        ) -> Raw;
        // Late-binding keeps SkyLight loadable while CoreGraphics initializes.
        let create = unsafe { a4d_sys::darwin_fn!(c"CGBitmapContextCreateWithData", Create) }?;
        let (width, height) = Self::dimensions(size);
        let stride = width * BYTES_PER_PIXEL as usize;
        let pixels = Arc::new(Pixels::new(id, height * stride));
        let lease = Arc::new(Lease {
            _pixels: pixels.clone(),
            returned: AtomicBool::new(false),
        });
        let info = Arc::into_raw(lease.clone()).cast_mut().cast();
        let space = color_space();
        let space = space.as_ref().map_or(null_mut(), cf::Object::as_raw);
        let context = unsafe {
            create(
                pixels.address.cast(),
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
        let Some(context) = (unsafe { cf::Object::from_owned(context) }) else {
            // No context will own the callback now. On a failed Create call
            // the API may already have returned the lease synchronously.
            unsafe { release_pixels(info, null_mut()) };
            return None;
        };
        Some(Self {
            context,
            pixels,
            width,
            height,
        })
    }

    pub fn matches(&self, size: Size) -> bool {
        (self.width, self.height) == Self::dimensions(size)
    }

    pub fn stride(&self) -> usize {
        self.width * BYTES_PER_PIXEL as usize
    }

    /// A hash of the current pixels.
    pub fn digest(&self) -> u64 {
        self.pixels.digest()
    }

    pub fn publish(&self, id: WindowId) -> bool {
        self.pixels.publish(id, self.width, self.height)
    }

    /// Clear the bitmap, draw the window's layer context (if any), then each
    /// surface rect bottom to top. Surface rects are window-relative with a
    /// top-left origin, in the same points as the bitmap's pixels.
    #[allow(unsafe_code)]
    pub fn render(&self, context: Option<&Object>, popup: bool, surfaces: &[(Rect, Object)]) {
        self.pixels.clear();
        type ContextFn = unsafe extern "C" fn(Raw);
        let graph = self.context.as_raw();
        let layer: *mut AnyObject = context.map_or(null_mut(), |context| {
            let context: *mut AnyObject = context.as_raw().cast();
            unsafe { msg_send![context, layer] }
        });
        if layer.is_null() && surfaces.is_empty() {
            return;
        }
        unsafe {
            if !layer.is_null() {
                if let Some(save) = a4d_sys::darwin_fn!(c"CGContextSaveGState", ContextFn) {
                    save(graph);
                }
                draw_layer(layer, graph);
                // Software readback omits the menu material behind the labels.
                // Composite a neutral backdrop behind the text, inside the rounded edges.
                if popup && self.width > 12 && self.height > 12 {
                    type Blend = unsafe extern "C" fn(Raw, i32);
                    type Color = unsafe extern "C" fn(Raw, f64, f64, f64, f64);
                    type Fill = unsafe extern "C" fn(Raw, Rect);
                    if let (Some(blend), Some(color), Some(fill)) = (
                        a4d_sys::darwin_fn!(c"CGContextSetBlendMode", Blend),
                        a4d_sys::darwin_fn!(c"CGContextSetRGBFillColor", Color),
                        a4d_sys::darwin_fn!(c"CGContextFillRect", Fill),
                    ) {
                        blend(graph, 21); // kCGBlendModeDestinationOver
                        color(graph, 0.925, 0.925, 0.925, 1.0);
                        fill(
                            graph,
                            Rect {
                                origin: Point { x: 6.0, y: 6.0 },
                                size: Size {
                                    width: (self.width - 12) as f64,
                                    height: (self.height - 12) as f64,
                                },
                            },
                        );
                    }
                }
                if let Some(restore) = a4d_sys::darwin_fn!(c"CGContextRestoreGState", ContextFn) {
                    restore(graph);
                }
            }
            for (rect, context) in surfaces {
                self.render_surface(graph, *rect, context);
            }
            if let Some(flush) = a4d_sys::darwin_fn!(c"CGContextFlush", ContextFn) {
                flush(graph);
            }
        }
    }

    /// Draw one surface's `CAContext` layer tree, clipped to its rect.
    ///
    /// CoreGraphics' bitmap origin is bottom-left, so the window-relative
    /// top-left rect `(x, y, w, h)` maps to `(x, height - y - h)`. The bitmap
    /// has one pixel per window point, so no further scale applies.
    #[allow(unsafe_code)]
    unsafe fn render_surface(&self, graph: Raw, rect: Rect, context: &Object) {
        type ContextFn = unsafe extern "C" fn(Raw);
        type Clip = unsafe extern "C" fn(Raw, Rect);
        type Translate = unsafe extern "C" fn(Raw, f64, f64);
        if rect.size.width < 1.0 || rect.size.height < 1.0 {
            return;
        }
        let context: *mut AnyObject = context.as_raw().cast();
        let layer: *mut AnyObject = unsafe { msg_send![context, layer] };
        if layer.is_null() {
            return;
        }
        let bottom = self.height as f64 - rect.origin.y - rect.size.height;
        let device = Rect {
            origin: Point {
                x: rect.origin.x,
                y: bottom,
            },
            size: rect.size,
        };
        unsafe {
            let (Some(save), Some(restore), Some(clip), Some(translate)) = (
                a4d_sys::darwin_fn!(c"CGContextSaveGState", ContextFn),
                a4d_sys::darwin_fn!(c"CGContextRestoreGState", ContextFn),
                a4d_sys::darwin_fn!(c"CGContextClipToRect", Clip),
                a4d_sys::darwin_fn!(c"CGContextTranslateCTM", Translate),
            ) else {
                return;
            };
            save(graph);
            clip(graph, device);
            translate(graph, device.origin.x, device.origin.y);
            draw_layer(layer, graph);
            restore(graph);
        }
    }
}

/// CoreGraphics' opaque context, declared so objc2 can encode a `CGContextRef`.
#[repr(C)]
struct CGContext {
    _opaque: [u8; 0],
}

// The encoding of `CGContextRef` in Objective-C method signatures.
#[allow(unsafe_code)]
unsafe impl RefEncode for CGContext {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGContext", &[]));
}

/// Send `renderInContext:` to a layer.
///
/// # Safety
/// `layer` must be a live `CALayer` and `graph` a live `CGContextRef`.
#[allow(unsafe_code)]
unsafe fn draw_layer(layer: *mut AnyObject, graph: Raw) {
    unsafe { msg_send![layer, renderInContext: graph.cast::<CGContext>()] }
}

#[allow(unsafe_code)]
pub fn color_space() -> Option<cf::Object> {
    type FromName = unsafe extern "C" fn(Raw) -> Raw;
    type DeviceRgb = unsafe extern "C" fn() -> Raw;
    let name = cf::string("kCGColorSpaceSRGB");
    if let Some(with_name) = unsafe { a4d_sys::darwin_fn!(c"CGColorSpaceCreateWithName", FromName) }
        && let Some(space) = unsafe { cf::Object::from_owned(with_name(name.as_raw())) }
    {
        return Some(space);
    }
    let device_rgb = unsafe { a4d_sys::darwin_fn!(c"CGColorSpaceCreateDeviceRGB", DeviceRgb) }?;
    unsafe { cf::Object::from_owned(device_rgb()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::rc::autoreleasepool;
    use objc2::runtime::AnyClass;
    use std::os::unix::fs::MetadataExt;

    // The tests create real bitmap contexts. SkyLight finds CoreGraphics at
    // runtime, so the test binary only has to load it.
    #[allow(unsafe_code)]
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {}

    #[allow(unsafe_code)]
    #[link(name = "QuartzCore", kind = "framework")]
    unsafe extern "C" {}

    #[test]
    #[allow(unsafe_code)]
    fn layers_accept_a_bitmap_context() {
        let size = Size {
            width: 4.0,
            height: 3.0,
        };
        let bitmap = Bitmap::new(size, None).expect("bitmap context");
        let class = AnyClass::get(c"CALayer").expect("CALayer");
        // objc2 checks the argument encoding against QuartzCore's in debug builds.
        autoreleasepool(|_| unsafe {
            let layer: *mut AnyObject = msg_send![class, layer];
            draw_layer(layer, bitmap.context.as_raw());
        });
    }

    #[test]
    fn pixels_live_until_core_graphics_releases_the_context() {
        let size = Size {
            width: 4.0,
            height: 3.0,
        };
        let bitmap = Bitmap::new(size, None).expect("bitmap context");
        let pixels = Arc::downgrade(&bitmap.pixels);
        // AppKit can keep the context after the window drops its bitmap.
        let context = bitmap.context.clone();
        drop(bitmap);
        assert!(pixels.upgrade().is_some());
        drop(context);
        assert!(pixels.upgrade().is_none());
    }

    #[test]
    #[allow(unsafe_code)]
    fn a_lease_is_returned_only_once() {
        let lease = Arc::new(Lease {
            _pixels: Arc::new(Pixels::new(None, 16)),
            returned: AtomicBool::new(false),
        });
        let info: Raw = Arc::into_raw(lease.clone()).cast_mut().cast();
        // CoreGraphics may run the callback before a failed Create call
        // returns, after which the failure path runs it again.
        unsafe {
            release_pixels(info, null_mut());
            release_pixels(info, null_mut());
        }
        assert_eq!(Arc::strong_count(&lease), 1);
    }

    #[test]
    #[allow(unsafe_code)]
    fn resizing_replaces_the_file_and_keeps_the_old_mapping() {
        let path =
            std::env::temp_dir().join(format!("a4d-backing-test-{}.shm", std::process::id()));
        let old = Pixels::shared(&path, 64).expect("first backing");
        unsafe { old.address.write_bytes(0x11, 64) };
        let old_inode = std::fs::metadata(&path).expect("first file").ino();

        let new = Pixels::shared(&path, 16).expect("second backing");
        let metadata = std::fs::metadata(&path).expect("second file");
        std::fs::remove_file(&path).expect("remove test backing");

        assert_ne!(metadata.ino(), old_inode);
        assert_eq!(metadata.len(), 16);
        // A context still drawing at the old size must not fault or see the
        // new file's contents.
        assert_eq!(unsafe { old.address.add(63).read_volatile() }, 0x11);
        assert_eq!(unsafe { new.address.read_volatile() }, 0);
    }

    #[test]
    #[allow(unsafe_code)]
    fn clear_does_not_overwrite_published_shared_backing() {
        let path = std::env::temp_dir().join(format!("a4d-clear-test-{}.shm", std::process::id()));
        let pixels = Pixels::shared(&path, 64).expect("shared backing");
        unsafe { pixels.address.write_bytes(0x22, 64) };
        assert!(pixels.publish(WindowId(1), 4, 4));
        assert_eq!(
            std::fs::read(&path).expect("published bytes"),
            vec![0x22; 64]
        );

        pixels.clear();
        assert!((0..64).all(|i| unsafe { pixels.address.add(i).read_volatile() == 0 }));
        assert_eq!(std::fs::read(&path).expect("after clear"), vec![0x22; 64]);

        assert!(!pixels.publish(WindowId(1), 4, 4));
        assert_eq!(
            std::fs::read(&path).expect("after skipped publish"),
            vec![0x22; 64]
        );
        std::fs::remove_file(&path).expect("remove test backing");
    }
}
