//! What both backends share: the server state, the client sockets, the window
//! mappings and the screenshot requests waiting for a renderer.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::time::Duration;

use calloop::generic::Generic;
use calloop::{InsertError, Interest, Mode};
use memmap2::Mmap;
use sugarplum_models::ScreenshotError;
use sugarplum_models::paths;
use sugarplum_windowserver_base::{
    Backings, Effects, Input, ScreenshotRequest, WindowKey, WindowListRequest, WindowServer,
};

use crate::ipc::IpcServer;

/// How long the screen may go without being drawn again.
pub const IDLE_REDRAW: Duration = Duration::from_millis(250);

/// Read-only mappings of the windows' shared pixels.
#[derive(Default)]
pub struct Mappings(HashMap<WindowKey, Mmap>);

impl Backings for Mappings {
    fn map(&mut self, key: WindowKey) {
        if self.0.contains_key(&key) {
            return;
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
            self.0.insert(key, mapping);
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

    fn pixels(&self, key: WindowKey) -> Option<&[u8]> {
        self.0.get(&key).map(|mapping| &mapping[..])
    }
}

/// For `?` on [`calloop::LoopHandle::insert_source`], whose error carries the
/// source back.
pub fn insert_error<T>(error: InsertError<T>) -> anyhow::Error {
    error.error.into()
}

pub struct Compositor {
    pub server: WindowServer<Mappings>,
    ipc: IpcServer,
    screenshots: Vec<ScreenshotRequest>,
    /// Where `OP_WINDOW_LIST` files go: the screenshot directory.
    debug_dir: PathBuf,
}

impl Compositor {
    pub const fn new(server: WindowServer<Mappings>, ipc: IpcServer, debug_dir: PathBuf) -> Self {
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
    pub fn input(&mut self, input: Input) -> Effects {
        // Stamp events in the host monotonic time domain shared with Darling.
        fn event_time_ns() -> u64 {
            let time = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
            time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64
        }

        let mut effects = self.server.input(input, event_time_ns());
        self.deliver(&mut effects);
        effects
    }

    /// Move the window fades to the present, and return whether any is running.
    pub fn tick(&mut self) -> bool {
        let time = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
        let now = time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64;
        self.server.tick(now)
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

    fn deliver(&mut self, effects: &mut Effects) {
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
}
