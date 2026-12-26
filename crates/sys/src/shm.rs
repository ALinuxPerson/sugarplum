//! Window pixel storage: a private drawing buffer and an optional shared mapping.

use memmap2::{MmapMut, MmapOptions};
use std::cell::UnsafeCell;
use std::fs::OpenOptions;
use std::hash::Hasher;
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Pixels that CoreGraphics draws into a private heap buffer while the
/// compositor reads the shared mapping. [`Pixels::publish`] copies one to the other.
///
/// Reads and writes of the pixels are synchronized by the caller: the render
/// path and the bitmap context's AppKit owner. No pixel reference escapes.
pub struct Pixels {
    _draw: Box<[UnsafeCell<u32>]>,
    shared: Option<UnsafeCell<MmapMut>>,
    address: *mut u8,
    bytes: usize,
}

// SAFETY: the allocation is stable and owned by this value.
unsafe impl Send for Pixels {}
// SAFETY: the caller synchronizes pixel access, as the type documents.
unsafe impl Sync for Pixels {}

impl Pixels {
    fn draw_buffer(bytes: usize) -> (Box<[UnsafeCell<u32>]>, *mut u8) {
        let draw: Box<[_]> = (0..bytes.div_ceil(4))
            .map(|_| UnsafeCell::new(0u32))
            .collect();
        let address = draw.as_ptr().cast_mut().cast();
        (draw, address)
    }

    /// Zeroed pixels of `bytes` length, rounded up to whole 32-bit words, with
    /// no shared mapping.
    pub fn private(bytes: usize) -> Self {
        let bytes = bytes.next_multiple_of(4);
        let (draw, address) = Self::draw_buffer(bytes);
        Self {
            _draw: draw,
            shared: None,
            address,
            bytes,
        }
    }

    /// Like [`Pixels::private`], also mapping a new world-writable file at `path`.
    ///
    /// Every call makes a new inode, so older mappings stay valid until their
    /// graphics contexts and the compositor release them.
    ///
    /// # Errors
    /// If the file cannot be created, sized, mapped or renamed into place.
    pub fn shared(path: &Path, bytes: usize) -> io::Result<Self> {
        let bytes = bytes.next_multiple_of(4);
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
            // SAFETY: the file was just created by this process under a unique
            // name, and nothing truncates it while it is mapped.
            let mapping = unsafe { MmapOptions::new().len(bytes).map_mut(&file) }?;
            std::fs::rename(&staging, path)?;
            let mut pixels = Self::private(bytes);
            pixels.shared = Some(UnsafeCell::new(mapping));
            Ok(pixels)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(staging);
        }
        result
    }

    /// The length of the drawing buffer in bytes.
    pub const fn len(&self) -> usize {
        self.bytes
    }

    /// Whether the buffer has no bytes.
    pub const fn is_empty(&self) -> bool {
        self.bytes == 0
    }

    pub(crate) const fn address(&self) -> *mut u8 {
        self.address
    }

    /// Zero the drawing buffer. The shared mapping is unchanged.
    pub const fn clear(&self) {
        // SAFETY: the buffer is `bytes` long, and the caller's render lock
        // prevents overlapping work on it.
        unsafe { self.address.write_bytes(0, self.bytes) };
    }

    fn word(&self, index: usize) -> u32 {
        assert!(index < self.bytes / 4);
        // SAFETY: the index was checked, and the buffer is a `u32` allocation.
        let pointer = unsafe { self.address.cast::<u32>().add(index) };
        // SAFETY: the pointer is valid. The read is volatile because
        // CoreGraphics writes these bytes behind Rust's back.
        unsafe { pointer.read_volatile() }
    }

    /// Whether every pixel is zero.
    pub fn is_blank(&self) -> bool {
        (0..self.bytes / 4).all(|i| self.word(i) == 0)
    }

    /// Whether the drawing buffer differs from the shared mapping, which holds
    /// the last published pixels. Without a mapping it always does.
    pub fn differs_from_published(&self) -> bool {
        let Some(mapping) = &self.shared else {
            return true;
        };
        // SAFETY: only `publish` writes the mapping, and the caller's render
        // lock keeps it from running during this read.
        let map = unsafe { &*mapping.get() };
        let length = self.bytes.min(map.len());
        self.drawn()[..length] != map[..length]
    }

    /// Feed the drawing buffer to `hasher`, to tell one frame from the next without keeping it.
    pub fn hash_drawn(&self, hasher: &mut impl Hasher) {
        hasher.write(self.drawn());
    }

    const fn drawn(&self) -> &[u8] {
        // SAFETY: the buffer is `bytes` long and initialized, and the slice does
        // not outlive `self`. The caller does not draw while reading.
        unsafe { std::slice::from_raw_parts(self.address, self.bytes) }
    }

    /// Copy the drawing buffer to the shared mapping and flush it. Does nothing
    /// without a mapping.
    ///
    /// # Errors
    /// If the mapping cannot be flushed. The pixels are copied anyway.
    pub fn publish(&self) -> io::Result<()> {
        let Some(mapping) = &self.shared else {
            return Ok(());
        };
        // SAFETY: only `publish` touches the mapping, and the caller's render
        // lock serializes publishes.
        let map = unsafe { &mut *mapping.get() };
        let length = self.bytes.min(map.len());
        map[..length].copy_from_slice(&self.drawn()[..length]);
        map.flush()
    }

    /// Write the drawing buffer to `target`, for debug dumps.
    ///
    /// # Errors
    /// Whatever `target` returns.
    pub fn write_to(&self, target: &mut impl Write) -> io::Result<()> {
        target.write_all(self.drawn())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    fn fill(pixels: &Pixels, byte: u8) {
        // SAFETY: the buffer is `len` bytes and the test has no other user.
        unsafe { pixels.address().write_bytes(byte, pixels.len()) };
    }

    fn contents(pixels: &Pixels) -> Vec<u8> {
        let mut bytes = Vec::new();
        pixels.write_to(&mut bytes).expect("copy");
        bytes
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("sugarplum-{name}-test-{}.shm", std::process::id()))
    }

    #[test]
    fn resizing_replaces_the_file_and_keeps_the_old_mapping() {
        let path = scratch("backing");
        let old = Pixels::shared(&path, 64).expect("first backing");
        fill(&old, 0x11);
        let old_inode = std::fs::metadata(&path).expect("first file").ino();

        let new = Pixels::shared(&path, 16).expect("second backing");
        let metadata = std::fs::metadata(&path).expect("second file");
        std::fs::remove_file(&path).expect("remove test backing");

        assert_ne!(metadata.ino(), old_inode);
        assert_eq!(metadata.len(), 16);
        // A context still drawing at the old size must not fault or see the
        // new file's contents.
        assert_eq!(contents(&old), vec![0x11; 64]);
        assert!(new.is_blank());
    }

    #[test]
    fn clear_does_not_overwrite_published_shared_backing() {
        let path = scratch("clear");
        let pixels = Pixels::shared(&path, 64).expect("shared backing");
        fill(&pixels, 0x22);
        pixels.publish().expect("publish");
        assert_eq!(std::fs::read(&path).expect("published"), vec![0x22; 64]);

        pixels.clear();
        assert!(pixels.is_blank());
        assert_eq!(std::fs::read(&path).expect("after clear"), vec![0x22; 64]);
        std::fs::remove_file(&path).expect("remove test backing");
    }

    #[test]
    fn a_frame_differs_until_it_is_published() {
        assert!(Pixels::private(12).differs_from_published());

        let path = scratch("differs");
        let pixels = Pixels::shared(&path, 12).expect("shared backing");
        assert!(!pixels.differs_from_published());
        // SAFETY: byte 8 is inside the 12-byte buffer.
        let last = unsafe { pixels.address().add(8) };
        // SAFETY: the pointer is valid and unshared.
        unsafe { last.write(1) };
        assert!(pixels.differs_from_published());
        pixels.publish().expect("publish");
        assert!(!pixels.differs_from_published());
        std::fs::remove_file(&path).expect("remove test backing");
    }
}
