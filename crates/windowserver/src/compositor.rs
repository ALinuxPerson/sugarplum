//! What both backends share: the server state, the client sockets, the window
//! mappings and the screenshot requests waiting for a renderer.

use std::fs::{self, File};
use std::io;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::time::Duration;

use calloop::generic::Generic;
use calloop::{InsertError, Interest, Mode};
use memmap2::Mmap;
use rustc_hash::FxHashMap;
use sugarplum_models::paths;
use sugarplum_models::{HostTime, PixelSize, ScreenshotError, Stride};
use sugarplum_windowserver_base::{
    Backings, Input, ScreenshotRequest, WindowKey, WindowListRequest,
};
use sugarplum_windowserver_mach::{MachWindowServer, Outgoing};

use crate::ipc::IpcServer;

/// How long the screen may go without being drawn again.
pub const IDLE_REDRAW: Duration = Duration::from_millis(250);

/// The present on the host's monotonic clock, which Darling's processes share.
fn host_time() -> HostTime {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    HostTime::new(Duration::new(time.tv_sec as u64, time.tv_nsec as u32))
}

/// Where a window's pixels are.
enum Pixels {
    /// A read-only mapping of the file the app's side draws into.
    Mapped(Mmap),
    /// The server's own copy of what a Mach client flushed from its backing ([`Backings::store`]), `size` pixels.
    Owned { size: PixelSize, bytes: Vec<u8> },
}

/// The windows' pixels: mappings of shared files, and buffers for what was read out of a Mach client's backing.
#[derive(Default)]
pub struct Mappings(FxHashMap<WindowKey, Pixels>);

impl Backings for Mappings {
    fn map(&mut self, key: WindowKey) {
        match self.0.get(&key) {
            Some(Pixels::Mapped(_)) => return,
            // A frame published through a file wins over the server's own copy, whether or not the file can be opened.
            Some(Pixels::Owned { .. }) => {
                self.0.remove(&key);
            }
            None => {}
        }
        let Ok(file) = File::open(paths::backing(key.0, key.1).into_path_buf()) else {
            return;
        };
        // SAFETY: the read-only mapping lets texture uploads use the shared
        // pixels without copying each frame first. This relies on the local
        // SkyLight producer keeping the backing valid while the compositor
        // reads it. A flush announces a frame but does not synchronize later
        // writes or prevent truncation while a mapping is in use.
        let mapping = unsafe { Mmap::map(&file) };
        if let Ok(mapping) = mapping {
            self.0.insert(key, Pixels::Mapped(mapping));
        }
    }

    fn unmap(&mut self, key: WindowKey) {
        self.0.remove(&key);
    }

    /// The window's buffer file belongs to a Mach connection's readback library, which learns the window is gone only
    /// from `WindowGone`, so the file is removed here at once. A tick that ran before the news can make it again; the
    /// library removes it once more when it drops the window. Only windows of that path come here: `unmap` leaves the
    /// files of the socket path alone, as it always did.
    fn discard(&mut self, key: WindowKey) {
        self.0.remove(&key);
        let path = paths::backing(key.0, key.1).into_path_buf();
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::debug!(path = %path.display(), %error, "window buffer not removed");
            }
        }
    }

    fn store(&mut self, key: WindowKey, size: PixelSize, first_row: u32, rows: &[u8]) {
        let row = Stride::packed(size.width).bytes();
        let blank = || Pixels::Owned {
            size,
            bytes: vec![0; row * size.height as usize],
        };
        let pixels = self.0.entry(key).or_insert_with(blank);
        if !matches!(pixels, Pixels::Owned { size: held, .. } if *held == size) {
            *pixels = blank();
        }
        let Pixels::Owned { bytes, .. } = pixels else {
            return;
        };
        let at = row * first_row as usize;
        match bytes.get_mut(at..at + rows.len()) {
            Some(target) => target.copy_from_slice(rows),
            None => tracing::debug!(
                pid = key.0.0,
                wid = key.1.0,
                first_row,
                len = rows.len(),
                "rows outside the window's buffer"
            ),
        }
    }

    fn pixels(&self, key: WindowKey) -> Option<&[u8]> {
        match self.0.get(&key)? {
            Pixels::Mapped(mapping) => Some(mapping),
            Pixels::Owned { bytes, .. } => Some(bytes),
        }
    }
}

/// For `?` on [`calloop::LoopHandle::insert_source`], whose error carries the
/// source back.
pub fn insert_error<T>(error: InsertError<T>) -> anyhow::Error {
    error.error.into()
}

pub struct Compositor {
    pub server: MachWindowServer<Mappings>,
    ipc: IpcServer,
    screenshots: Vec<ScreenshotRequest>,
    /// Where `OP_WINDOW_LIST` files go: the screenshot directory.
    debug_dir: PathBuf,
}

impl Compositor {
    pub const fn new(
        server: MachWindowServer<Mappings>,
        ipc: IpcServer,
        debug_dir: PathBuf,
    ) -> Self {
        Self {
            server,
            ipc,
            screenshots: Vec::new(),
            debug_dir,
        }
    }

    /// The event source that calls for [`Compositor::poll`].
    pub fn client_source(&self) -> io::Result<Generic<OwnedFd>> {
        Ok(Generic::new(
            self.ipc.readiness_fd()?,
            Interest::READ,
            Mode::Level,
        ))
    }

    /// Write the events queued while dispatching.
    pub fn flush(&mut self) {
        self.ipc.flush();
    }

    pub fn resume_accepting(&mut self) {
        self.ipc.resume_accepting();
    }

    /// Serve the clients. Returns whether the screen changed.
    pub fn poll(&mut self) -> bool {
        self.advance();
        let effects = self.ipc.poll(&mut self.server);
        self.screenshots.extend(effects.screenshots);
        for request in &effects.window_lists {
            self.write_window_list(request);
        }
        effects.redraw
    }

    /// Write a window list (atomically, like a screenshot) and answer the requester.
    fn write_window_list(&mut self, request: &WindowListRequest) {
        let path = self.debug_dir.join(&request.name);
        let temp = self
            .debug_dir
            .join(format!(".{}.{}.tmp", request.name, std::process::id()));
        let written = fs::create_dir_all(&self.debug_dir)
            .and_then(|()| fs::write(&temp, &request.json))
            .and_then(|()| fs::rename(&temp, &path));
        let result = match written {
            Ok(()) => {
                tracing::info!(path = %path.display(), windows = request.count, "window list saved");
                Ok(())
            }
            Err(error) => {
                let _ = fs::remove_file(&temp);
                tracing::warn!(name = %request.name, %error, "window list failed");
                Err(ScreenshotError::Write)
            }
        };
        let mut effects = self.server.complete_window_list(request, result);
        self.deliver(&mut effects);
    }

    /// Route input. The returned effects have no deliveries left in them.
    pub fn input(&mut self, input: Input) -> Outgoing {
        let mut effects = self.server.input(input, host_time());
        self.deliver(&mut effects);
        effects
    }

    /// Move the window fades to the present, and return whether any is running. A front app report that has waited too long
    /// for the relay is given up.
    pub fn tick(&mut self) -> bool {
        self.advance();
        self.server.tick(host_time())
    }

    /// Whether anything waits for [`Compositor::tick`]: a window fade, or a front app report.
    pub fn needs_ticks(&self) -> bool {
        self.server.server().fading() || self.server.awaits_front_report()
    }

    /// Tell the server the time.
    fn advance(&mut self) {
        let mut effects = self.server.advance(host_time());
        self.deliver(&mut effects);
    }

    /// Take the screenshot requests received so far.
    pub fn take_screenshots(&mut self) -> Vec<ScreenshotRequest> {
        std::mem::take(&mut self.screenshots)
    }

    /// Reply to a screenshot request.
    pub fn complete_screenshot(
        &mut self,
        request: &ScreenshotRequest,
        result: Result<(), ScreenshotError>,
        size: (u32, u32),
    ) {
        let mut effects = self
            .server
            .complete_screenshot(request.pid, request.seq, result, size);
        self.deliver(&mut effects);
    }

    fn deliver(&mut self, effects: &mut Outgoing) {
        for delivery in effects.deliveries.drain(..) {
            self.ipc.clients.deliver(delivery);
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{Pid, WindowId};

    use super::*;

    #[test]
    fn a_discarded_window_loses_its_file_and_an_unmapped_one_keeps_it() {
        // The file's name has this test process's pid, which no app has.
        let key: WindowKey = (Pid(std::process::id()), WindowId(77));
        let path = paths::backing(key.0, key.1).into_path_buf();
        paths::create_runtime_dirs(paths::runtime_dir()).unwrap();
        fs::write(&path, [7u8; 64]).unwrap();
        let mut mappings = Mappings::default();
        mappings.map(key);
        assert_eq!(mappings.pixels(key).map(<[u8]>::len), Some(64));
        // `unmap` is what a resize does and what the socket path's windows get: the file stays, and maps again.
        mappings.unmap(key);
        assert!(mappings.pixels(key).is_none());
        assert!(path.exists());
        mappings.map(key);
        assert!(mappings.pixels(key).is_some());
        // `discard` drops the mapping and the file; a file that is already gone is not an error.
        mappings.discard(key);
        assert!(mappings.pixels(key).is_none());
        assert!(!path.exists());
        mappings.discard(key);
    }

    #[test]
    fn stored_rows_are_kept_in_a_buffer_of_the_windows_size_until_a_file_replaces_it() {
        // A window number of its own: the file is shared with no other test.
        let key: WindowKey = (Pid(std::process::id()), WindowId(78));
        let path = paths::backing(key.0, key.1).into_path_buf();
        paths::create_runtime_dirs(paths::runtime_dir()).unwrap();
        let _ = fs::remove_file(&path);
        let mut mappings = Mappings::default();
        let size = PixelSize::new(2, 3);
        // One row of three: the others are transparent.
        mappings.store(key, size, 1, &[9; 8]);
        let mut want = [0u8; 24];
        want[8..16].fill(9);
        assert_eq!(mappings.pixels(key), Some(&want[..]));
        mappings.store(key, size, 2, &[4; 8]);
        want[16..].fill(4);
        assert_eq!(mappings.pixels(key), Some(&want[..]));
        // Rows that do not fit change nothing.
        mappings.store(key, size, 2, &[1; 16]);
        assert_eq!(mappings.pixels(key), Some(&want[..]));
        // Another size starts again.
        mappings.store(key, PixelSize::new(1, 1), 0, &[5; 4]);
        assert_eq!(mappings.pixels(key), Some(&[5; 4][..]));
        // Mapping drops the buffer even when there is no file yet, and maps the file when there is one.
        mappings.map(key);
        assert!(mappings.pixels(key).is_none());
        mappings.store(key, size, 0, &[3; 24]);
        fs::write(&path, [7u8; 64]).unwrap();
        mappings.map(key);
        assert_eq!(mappings.pixels(key), Some(&[7u8; 64][..]));
        // Stored rows replace a mapping, and leave the file.
        mappings.store(key, size, 0, &[2; 8]);
        assert_eq!(mappings.pixels(key).map(<[u8]>::len), Some(24));
        assert!(path.exists());
        mappings.discard(key);
        assert!(mappings.pixels(key).is_none() && !path.exists());
    }
}
