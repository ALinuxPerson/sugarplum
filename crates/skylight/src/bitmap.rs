//! QuartzCore readback and the pixel storage retained by each bitmap context.

use a4d_base::{BITMAP_INFO_ARGB8888, BYTES_PER_PIXEL, backing_path, darling_host_path};
use a4d_sys::darwin::Size;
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

enum Storage {
    Shared(UnsafeCell<MmapMut>),
    Heap(Box<[UnsafeCell<u32>]>),
}

// CoreGraphics retains the stable address for the life of the context.
struct Pixels {
    storage: Storage,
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
            let mut mapping = unsafe { MmapOptions::new().len(bytes).map_mut(&file) }?;
            let address = mapping.as_mut_ptr();
            std::fs::rename(&staging, path)?;
            Ok(Self {
                storage: Storage::Shared(UnsafeCell::new(mapping)),
                address,
                bytes,
            })
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(staging);
        }
        result
    }

    fn new(id: Option<u32>, bytes: usize) -> Self {
        if let Some(id) = id {
            let path = darling_host_path(&backing_path(std::process::id(), id));
            match Self::shared(&path, bytes) {
                Ok(pixels) => return pixels,
                Err(error) => tracing::warn!(wid = id, %error, "shared backing unavailable"),
            }
        }
        let heap: Box<[_]> = (0..bytes / 4).map(|_| UnsafeCell::new(0u32)).collect();
        Self {
            address: heap.as_ptr().cast_mut().cast(),
            storage: Storage::Heap(heap),
            bytes,
        }
    }

    #[allow(unsafe_code)]
    fn clear(&self) {
        // The render lock prevents overlapping readback work on this backing.
        unsafe { self.address.write_bytes(0, self.bytes) };
    }

    #[allow(unsafe_code)]
    fn publish(&self, id: u32, width: usize, height: usize) -> bool {
        // Read the pixel storage through raw pointers. CoreGraphics has completed
        // this pass before it is announced to the compositor.
        let painted = (0..self.bytes / 4)
            .any(|i| unsafe { self.address.cast::<u32>().add(i).read_volatile() != 0 });
        if !painted {
            return false;
        }
        match &self.storage {
            Storage::Shared(mapping) => {
                let map = unsafe { &*mapping.get() };
                if let Err(error) = map.flush() {
                    tracing::debug!(wid = id, %error, "backing flush failed");
                }
            }
            Storage::Heap(heap) => debug_assert_eq!(heap.len() * 4, self.bytes),
        }
        if tracing::enabled!(tracing::Level::DEBUG) {
            let _ = (|| -> io::Result<()> {
                let mut dump = File::create(format!("/tmp/aqua-win-{id}.bgra"))?;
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
    pub fn new(size: Size, id: Option<u32>) -> Option<Self> {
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

    pub fn publish(&self, id: u32) -> bool {
        self.pixels.publish(id, self.width, self.height)
    }

    #[allow(unsafe_code)]
    pub fn render(&self, context: &Object, popup: bool) {
        self.pixels.clear();
        type ContextFn = unsafe extern "C" fn(Raw);
        let graph = self.context.as_raw();
        let context: *mut AnyObject = context.as_raw().cast();
        let layer: *mut AnyObject = unsafe { msg_send![context, layer] };
        if layer.is_null() {
            return;
        }
        unsafe {
            if let Some(save) = a4d_sys::darwin_fn!(c"CGContextSaveGState", ContextFn) {
                save(graph);
            }
            draw_layer(layer, graph);
            // Software readback omits the menu material behind the labels.
            // Composite a neutral backdrop behind the text, inside the rounded edges.
            if popup && self.width > 12 && self.height > 12 {
                use a4d_sys::darwin::{Point, Rect};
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
            if let Some(flush) = a4d_sys::darwin_fn!(c"CGContextFlush", ContextFn) {
                flush(graph);
            }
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
}
