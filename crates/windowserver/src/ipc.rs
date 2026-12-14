use a4d_base::{
    APP_POLICY_UI_ELEMENT, AQUA_MAGIC, AquaIpcMsg, BYTES_PER_PIXEL, FRAME_LEN, OP_ACTIVATE_PID,
    OP_APP_ACTIVATE, OP_APP_POLICY, OP_CREATE, OP_FLUSH, OP_KEYBOARD_LAYOUT, OP_LEVEL, OP_MOVE,
    OP_ORDER, OP_POINTER_MOTION, OP_RELEASE, OP_SCREENSHOT, OP_SHAPE, OP_STATUS_FRAME,
    OP_STATUS_ITEM, OP_TITLE, SCREENSHOT_CURSOR, SCREENSHOT_OUTPUT, backing_path,
};
use memmap2::Mmap;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

/// `kCGDockWindowLevel`.
pub const DOCK_LEVEL: i32 = 20;

pub struct AquaWindow {
    pub pid: u32,
    pub wid: u32,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub stride: u32,
    pub level: i32,
    pub mapped: bool,
    pub explicitly_hidden: bool,
    pub title: String,
    pub dirty: bool,
    pub shm_path: PathBuf,
    pub mmap: Option<Mmap>,
    /// Set by the renderer after the first successful texture import.
    pub presented: bool,
}

impl AquaWindow {
    fn new(pid: u32, wid: u32) -> Self {
        Self {
            pid,
            wid,
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            stride: 0,
            level: 0,
            mapped: false,
            explicitly_hidden: false,
            title: String::new(),
            dirty: false,
            shm_path: backing_path(pid, wid),
            mmap: None,
            presented: false,
        }
    }
}

impl AquaWindow {
    pub fn is_menubar(&self) -> bool {
        self.title == "Menubar"
    }

    pub fn is_dock(&self) -> bool {
        self.level == DOCK_LEVEL
    }

    pub fn is_focusable(&self) -> bool {
        !self.is_menubar() && !self.is_dock() && self.level != a4d_base::STATUS_LEVEL
    }

    fn pixel_opaque(&self, dx: i64, dy: i64) -> bool {
        if !self.is_dock() {
            return true;
        }
        let (Ok(x), Ok(y)) = (usize::try_from(dx), usize::try_from(dy)) else {
            return false;
        };
        let Some(offset) = y
            .checked_mul(self.stride as usize)
            .and_then(|row| row.checked_add(x.checked_mul(4)?.checked_add(3)?))
        else {
            return false;
        };
        self.mmap
            .as_ref()
            .and_then(|mmap| mmap.get(offset))
            .is_some_and(|&alpha| alpha != 0)
    }
}

pub type WindowKey = (u32, u32);

/// A parsed `OP_SCREENSHOT` request waiting for the renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenshotRequest {
    pub pid: u32,
    pub seq: u32,
    pub name: String,
    pub flags: i32,
}

impl ScreenshotRequest {
    pub fn wants_cursor(&self) -> bool {
        self.flags & SCREENSHOT_CURSOR != 0
    }

    pub fn wants_output(&self) -> bool {
        self.flags & SCREENSHOT_OUTPUT != 0
    }
}

struct IpcClient {
    stream: UnixStream,
    pid: Option<u32>,
    buf: Vec<u8>,
    outgoing: VecDeque<[u8; FRAME_LEN]>,
    written: usize,
}

impl IpcClient {
    fn flush_input(&mut self) -> io::Result<()> {
        while let Some(frame) = self.outgoing.front() {
            match self.stream.write(&frame[self.written..]) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => {
                    self.written += n;
                    if self.written == frame.len() {
                        self.outgoing.pop_front();
                        self.written = 0;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

pub struct IpcServer {
    listener: UnixListener,
    socket_path: PathBuf,
    clients: Vec<IpcClient>,
    pub windows: BTreeMap<WindowKey, AquaWindow>,
    order: Vec<WindowKey>,
    desktop_width: u32,
    status: Vec<WindowKey>,
    pub active_pid: Option<u32>,
    seen_pids: HashSet<u32>,
    ui_element_pids: HashSet<u32>,
    layout_sent: HashSet<u32>,
    keyboard_layout: String,
    screenshots: VecDeque<ScreenshotRequest>,
}

impl IpcServer {
    pub fn bind(socket_path: &Path, desktop_width: u32) -> io::Result<Self> {
        if socket_path.exists() {
            let _ = fs::remove_file(socket_path);
        }
        if let Some(parent) = socket_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let listener = UnixListener::bind(socket_path)?;
        listener.set_nonblocking(true)?;
        fs::set_permissions(socket_path, fs::Permissions::from_mode(0o666))?;
        tracing::info!("listening on unix socket {}", socket_path.display());
        Ok(Self {
            listener,
            socket_path: socket_path.to_path_buf(),
            clients: Vec::new(),
            windows: BTreeMap::new(),
            order: Vec::new(),
            desktop_width,
            status: Vec::new(),
            active_pid: None,
            seen_pids: HashSet::new(),
            ui_element_pids: HashSet::new(),
            layout_sent: HashSet::new(),
            keyboard_layout: "us".to_string(),
            screenshots: VecDeque::new(),
        })
    }

    pub fn set_keyboard_layout(&mut self, layout: String) {
        self.keyboard_layout = layout;
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if stream.set_nonblocking(true).is_ok() {
                        tracing::info!("client connected (total={})", self.clients.len() + 1);
                        self.clients.push(IpcClient {
                            stream,
                            pid: None,
                            buf: Vec::with_capacity(256),
                            outgoing: VecDeque::new(),
                            written: 0,
                        });
                    }
                }
                Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    tracing::warn!("accept error: {e}");
                    break;
                }
            }
        }

        let mut msgs = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut closed = Vec::new();
        let mut i = 0;
        while i < self.clients.len() {
            let mut disconnected = self.clients[i].flush_input().is_err();
            while !disconnected {
                match self.clients[i].stream.read(&mut tmp) {
                    Ok(0) => {
                        disconnected = true;
                        break;
                    }
                    Ok(n) => {
                        self.clients[i].buf.extend_from_slice(&tmp[..n]);
                        while self.clients[i].buf.len() >= FRAME_LEN {
                            let mut frame = [0u8; FRAME_LEN];
                            frame.copy_from_slice(&self.clients[i].buf[..FRAME_LEN]);
                            self.clients[i].buf.drain(..FRAME_LEN);
                            let msg = AquaIpcMsg::from_bytes(&frame);
                            if msg.magic != AQUA_MAGIC || msg.pid == 0 {
                                continue;
                            }
                            let pid = self.clients[i].pid.get_or_insert(msg.pid);
                            if *pid == msg.pid {
                                msgs.push(msg);
                            }
                        }
                    }
                    Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) => {
                        tracing::debug!("client read closed: {e}");
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected {
                if let Some(pid) = self.clients.remove(i).pid {
                    closed.push(pid);
                }
                tracing::info!("client disconnected (remaining={})", self.clients.len());
            } else {
                i += 1;
            }
        }

        for msg in msgs {
            if self.handle_msg(msg) {
                changed = true;
            }
        }
        for pid in closed {
            if !self.clients.iter().any(|client| client.pid == Some(pid)) {
                let count = self.windows.len();
                self.windows.retain(|&(owner, _), _| owner != pid);
                self.order.retain(|&(owner, _)| owner != pid);
                self.status.retain(|&(owner, _)| owner != pid);
                self.layout_status(None);
                self.ui_element_pids.remove(&pid);
                changed |= self.windows.len() != count;
                if self.active_pid == Some(pid) {
                    self.active_pid = None;
                    if let Some((next, _)) = self.front_window() {
                        self.activate(next);
                    }
                    changed = true;
                }
            }
        }
        changed
    }

    fn send_keyboard_layout(&mut self, pid: u32) {
        let mut text = [0u8; 24];
        let bytes = self.keyboard_layout.as_bytes();
        let len = bytes.len().min(23);
        text[..len].copy_from_slice(&bytes[..len]);
        tracing::info!(
            "OP_KEYBOARD_LAYOUT pid={} layout={}",
            pid,
            self.keyboard_layout
        );
        self.queue(
            pid,
            AquaIpcMsg {
                magic: AQUA_MAGIC,
                op: OP_KEYBOARD_LAYOUT,
                wid: 0,
                pid,
                x: 0,
                y: 0,
                w: 0,
                h: 0,
                arg0: 0,
                seq: 0,
                text,
            },
        );
    }

    // Registration order, independent of stacking and per-process window IDs.
    fn layout_status(&mut self, notify: Option<WindowKey>) {
        let mut right = self.desktop_width;
        for index in 0..self.status.len() {
            let key @ (pid, wid) = self.status[index];
            let Some(win) = self.windows.get_mut(&key) else {
                continue;
            };
            right = right.saturating_sub(win.w);
            if (win.x, win.y) == (right as i32, 0) && notify != Some(key) {
                continue;
            }
            win.x = right as i32;
            win.y = 0;
            let frame = AquaIpcMsg {
                magic: AQUA_MAGIC,
                op: OP_STATUS_FRAME,
                pid,
                wid,
                x: win.x,
                y: win.y,
                w: win.w,
                h: win.h,
                arg0: 0,
                seq: 0,
                text: [0; 24],
            };
            tracing::info!(pid, wid, x = frame.x, width = frame.w, "status frame");
            self.queue(pid, frame);
        }
    }

    fn handle_msg(&mut self, msg: AquaIpcMsg) -> bool {
        if self.layout_sent.insert(msg.pid) {
            self.send_keyboard_layout(msg.pid);
        }
        let key = (msg.pid, msg.wid);
        if !self.windows.contains_key(&key) && (OP_CREATE..=OP_FLUSH).contains(&msg.op) {
            self.order.push(key);
        }
        let status = self.status.contains(&key);
        // A move or flush may have been sent before the slot reply arrived.
        let mut msg = msg;
        if status && let Some(win) = self.windows.get(&key) {
            msg.x = win.x;
            msg.y = win.y;
        }
        let resized = status
            && matches!(msg.op, OP_CREATE | OP_SHAPE | OP_FLUSH)
            && self
                .windows
                .get(&key)
                .is_some_and(|w| (w.w, w.h) != (msg.w, msg.h));
        let changed = match msg.op {
            OP_STATUS_ITEM => {
                let register = msg.arg0 != 0;
                if register && !status && self.windows.contains_key(&key) {
                    self.status.push(key);
                } else if !register {
                    self.status.retain(|&k| k != key);
                }
                self.layout_status(register.then_some(key));
                true
            }
            OP_APP_POLICY => {
                let ui_element = msg.arg0 == APP_POLICY_UI_ELEMENT;
                tracing::info!("OP_APP_POLICY pid={} ui_element={}", msg.pid, ui_element);
                if ui_element {
                    self.ui_element_pids.insert(msg.pid);
                } else {
                    self.ui_element_pids.remove(&msg.pid);
                }
                false
            }
            OP_CREATE => {
                let win = self
                    .windows
                    .entry(key)
                    .or_insert_with(|| AquaWindow::new(msg.pid, msg.wid));
                win.x = msg.x;
                win.y = msg.y;
                win.w = msg.w;
                win.h = msg.h;
                tracing::info!(
                    "OP_CREATE pid={} wid={} pos=({},{}) size={}x{}",
                    msg.pid,
                    msg.wid,
                    msg.x,
                    msg.y,
                    msg.w,
                    msg.h
                );
                true
            }
            OP_SHAPE => {
                let win = self
                    .windows
                    .entry(key)
                    .or_insert_with(|| AquaWindow::new(msg.pid, msg.wid));
                win.x = msg.x;
                win.y = msg.y;
                if win.w != msg.w || win.h != msg.h {
                    win.mmap = None;
                }
                win.w = msg.w;
                win.h = msg.h;
                tracing::info!(
                    "OP_SHAPE pid={} wid={} rect=({},{},{}x{})",
                    msg.pid,
                    msg.wid,
                    msg.x,
                    msg.y,
                    msg.w,
                    msg.h
                );
                true
            }
            OP_MOVE => {
                let win = self
                    .windows
                    .entry(key)
                    .or_insert_with(|| AquaWindow::new(msg.pid, msg.wid));
                win.x = msg.x;
                win.y = msg.y;
                tracing::info!(
                    "OP_MOVE pid={} wid={} ({},{})",
                    msg.pid,
                    msg.wid,
                    msg.x,
                    msg.y
                );
                true
            }
            OP_ORDER => {
                let win = self
                    .windows
                    .entry(key)
                    .or_insert_with(|| AquaWindow::new(msg.pid, msg.wid));
                win.explicitly_hidden = msg.arg0 == 0;
                win.mapped = msg.arg0 != 0;
                let first = win.mapped && win.is_focusable();
                self.order.retain(|&item| item != key);
                let relative = self.order.iter().position(|&item| item == (msg.pid, msg.w));
                let index = match (msg.arg0, relative) {
                    (place, Some(index)) if place > 0 => index + 1,
                    (_, Some(index)) => index,
                    (place, None) if place < 0 => 0,
                    _ => self.order.len(),
                };
                self.order.insert(index, key);
                tracing::info!(
                    "OP_ORDER pid={} wid={} place={}",
                    msg.pid,
                    msg.wid,
                    msg.arg0
                );
                self.note_launch(msg.pid, first);
                true
            }
            OP_TITLE => {
                let win = self
                    .windows
                    .entry(key)
                    .or_insert_with(|| AquaWindow::new(msg.pid, msg.wid));
                win.title = msg.text_str();
                tracing::info!(
                    "OP_TITLE pid={} wid={} title=\"{}\"",
                    msg.pid,
                    msg.wid,
                    win.title
                );
                true
            }
            OP_FLUSH => {
                let win = self
                    .windows
                    .entry(key)
                    .or_insert_with(|| AquaWindow::new(msg.pid, msg.wid));
                win.x = msg.x;
                win.y = msg.y;
                if win.w != msg.w || win.h != msg.h || win.mmap.is_none() {
                    win.mmap = None;
                    if let Ok(file) = File::open(&win.shm_path) {
                        // Keep the read-only mapping so texture uploads can use the
                        // shared pixels directly without copying each frame first.
                        // This relies on the local SkyLight producer keeping the
                        // backing valid while the compositor reads it. OP_FLUSH
                        // announces a frame but does not synchronize later writes
                        // or prevent truncation while a mapping is in use.
                        #[allow(
                            unsafe_code,
                            reason = "Reuse the shared pixels for texture uploads"
                        )]
                        let mapping = unsafe { Mmap::map(&file) };
                        if let Ok(map) = mapping {
                            win.mmap = Some(map);
                        }
                    }
                }
                win.w = msg.w;
                win.h = msg.h;
                win.stride = if msg.arg0 > 0 {
                    msg.arg0 as u32
                } else {
                    msg.w * BYTES_PER_PIXEL
                };
                win.dirty = true;
                if win.w > 0 && win.h > 0 && !win.explicitly_hidden {
                    win.mapped = true;
                }
                tracing::info!(
                    "OP_FLUSH pid={} wid={} pos=({},{}) size={}x{} stride={} seq={}",
                    msg.pid,
                    msg.wid,
                    win.x,
                    win.y,
                    win.w,
                    win.h,
                    win.stride,
                    msg.seq
                );
                let first = win.mapped && win.is_focusable();
                self.note_launch(msg.pid, first);
                true
            }
            OP_RELEASE => {
                let front = self.active_pid == Some(msg.pid) && self.front_window() == Some(key);
                self.windows.remove(&key);
                if status {
                    self.status.retain(|&k| k != key);
                    self.layout_status(None);
                }
                self.order.retain(|&item| item != key);
                tracing::info!("OP_RELEASE pid={} wid={}", msg.pid, msg.wid);
                // AppKit can close its last document without disconnecting.
                // Activate the same window owner that will receive the next key.
                if front && let Some((next, _)) = self.front_window() {
                    self.activate(next);
                }
                true
            }
            OP_LEVEL => {
                if let Some(win) = self.windows.get_mut(&key) {
                    win.level = msg.arg0;
                    tracing::info!(
                        "OP_LEVEL pid={} wid={} level={}",
                        msg.pid,
                        msg.wid,
                        win.level
                    );
                    true
                } else {
                    false
                }
            }
            OP_ACTIVATE_PID => {
                let target = u32::try_from(msg.arg0).unwrap_or(0);
                if target == 0 {
                    return false;
                }
                let raised: Vec<WindowKey> = self
                    .order
                    .iter()
                    .copied()
                    .filter(|k| {
                        k.0 == target
                            && self
                                .windows
                                .get(k)
                                .is_some_and(|w| w.mapped && w.is_focusable())
                    })
                    .collect();
                if raised.is_empty() {
                    tracing::info!(
                        "OP_ACTIVATE_PID requester={} target={} (no focusable windows)",
                        msg.pid,
                        target
                    );
                    return false;
                }
                self.order.retain(|k| !raised.contains(k));
                self.order.extend(raised);
                tracing::info!("OP_ACTIVATE_PID requester={} target={}", msg.pid, target);
                self.activate(target);
                true
            }
            OP_SCREENSHOT => {
                let name = msg.text_str();
                if crate::screenshot::valid_name(&name) {
                    self.screenshots.push_back(ScreenshotRequest {
                        pid: msg.pid,
                        seq: msg.seq,
                        name,
                        flags: msg.arg0,
                    });
                } else {
                    tracing::warn!("screenshot failed name={name:?} error=invalid name");
                    self.reply_screenshot(msg.pid, msg.seq, crate::screenshot::ERR_NAME, (0, 0));
                }
                false
            }
            other => {
                tracing::debug!("unhandled op={} pid={} wid={}", other, msg.pid, msg.wid);
                false
            }
        };
        if resized {
            self.layout_status(Some(key));
        }
        changed
    }

    fn note_launch(&mut self, pid: u32, mapped: bool) {
        if mapped && self.seen_pids.insert(pid) && !self.ui_element_pids.contains(&pid) {
            self.activate(pid);
        }
    }

    pub fn activate(&mut self, pid: u32) -> bool {
        if self.active_pid == Some(pid) {
            return false;
        }
        let previous = self.active_pid.replace(pid);
        tracing::info!("OP_APP_ACTIVATE pid={} previous={:?}", pid, previous);
        if let Some(previous) = previous {
            self.send_app(previous, 0);
        }
        self.send_app(pid, 1);
        true
    }

    fn send_app(&mut self, pid: u32, active: i32) {
        self.queue(
            pid,
            AquaIpcMsg {
                magic: AQUA_MAGIC,
                op: OP_APP_ACTIVATE,
                wid: 0,
                pid,
                x: 0,
                y: 0,
                w: 0,
                h: 0,
                arg0: active,
                seq: 0,
                text: [0; 24],
            },
        );
    }

    pub fn visible_windows(&self) -> impl DoubleEndedIterator<Item = &AquaWindow> {
        let windows = self.order.iter().filter_map(|key| self.windows.get(key));
        let active = self.active_pid;
        let visible = move |win: &&AquaWindow| {
            win.mapped && win.presented && (!win.is_menubar() || Some(win.pid) == active)
        };
        windows
            .clone()
            .filter(visible)
            .filter(|win| !win.is_menubar() && win.level < DOCK_LEVEL)
            .chain(
                windows
                    .clone()
                    .filter(visible)
                    .filter(|win| !win.is_menubar() && win.level == DOCK_LEVEL),
            )
            .chain(
                windows
                    .clone()
                    .filter(visible)
                    .filter(|win| win.is_menubar()),
            )
            .chain(
                windows
                    .filter(visible)
                    .filter(|win| !win.is_menubar() && win.level > DOCK_LEVEL),
            )
    }

    pub fn front_window(&self) -> Option<WindowKey> {
        self.visible_windows()
            .rev()
            .find(|win| win.is_focusable())
            .map(|win| (win.pid, win.wid))
    }

    pub fn front_window_for(&self, pid: u32) -> Option<WindowKey> {
        self.visible_windows()
            .rev()
            .find(|win| win.pid == pid && win.is_focusable())
            .map(|win| (win.pid, win.wid))
    }

    pub fn window_at(&self, x: i32, y: i32) -> Option<WindowKey> {
        self.visible_windows()
            .rev()
            .find(|win| {
                let dx = i64::from(x) - i64::from(win.x);
                let dy = i64::from(y) - i64::from(win.y);
                (0..i64::from(win.w)).contains(&dx)
                    && (0..i64::from(win.h)).contains(&dy)
                    && win.pixel_opaque(dx, dy)
            })
            .map(|win| (win.pid, win.wid))
    }

    /// Take the screenshot requests received so far.
    pub fn take_screenshots(&mut self) -> Vec<ScreenshotRequest> {
        self.screenshots.drain(..).collect()
    }

    /// Reply to a screenshot request with `code` 0 for success or a positive error code.
    pub fn reply_screenshot(&mut self, pid: u32, seq: u32, code: i32, size: (u32, u32)) {
        self.queue(
            pid,
            AquaIpcMsg {
                magic: AQUA_MAGIC,
                op: OP_SCREENSHOT,
                wid: 0,
                pid,
                x: 0,
                y: 0,
                w: size.0,
                h: size.1,
                arg0: code,
                seq,
                text: [0; 24],
            },
        );
        if let Some(client) = self.clients.iter_mut().find(|c| c.pid == Some(pid)) {
            let _ = client.flush_input();
        }
    }

    pub fn send_input(&mut self, target: WindowKey, mut msg: AquaIpcMsg) {
        msg.wid = target.1;
        self.queue(target.0, msg);
    }

    fn queue(&mut self, pid: u32, mut msg: AquaIpcMsg) {
        let Some(client) = self.clients.iter_mut().find(|c| c.pid == Some(pid)) else {
            return;
        };
        msg.pid = pid;
        if msg.op == OP_POINTER_MOTION && client.outgoing.len() > usize::from(client.written != 0) {
            if let Some(frame) = client.outgoing.back_mut() {
                if AquaIpcMsg::from_bytes(frame).op == OP_POINTER_MOTION {
                    *frame = msg.to_bytes();
                    return;
                }
            }
        }
        if client.outgoing.len() >= 256 {
            let _ = client.stream.shutdown(std::net::Shutdown::Both);
            return;
        }
        client.outgoing.push_back(msg.to_bytes());
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static TEST_COUNTER: AtomicU32 = AtomicU32::new(1);

    fn temp_server() -> IpcServer {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("a4d-ipc-test-{}-{id}.sock", std::process::id()));
        IpcServer::bind(&path, 1280).expect("bind test ipc socket")
    }

    fn msg(op: u32, pid: u32, wid: u32, arg0: i32) -> AquaIpcMsg {
        AquaIpcMsg {
            magic: AQUA_MAGIC,
            op,
            wid,
            pid,
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            arg0,
            seq: 0,
            text: [0; 24],
        }
    }

    fn add_window(
        server: &mut IpcServer,
        pid: u32,
        wid: u32,
        title: &str,
        level: i32,
        bounds: (i32, i32, u32, u32),
    ) {
        let key = (pid, wid);
        let mut win = AquaWindow::new(pid, wid);
        win.title = title.to_string();
        win.level = level;
        win.x = bounds.0;
        win.y = bounds.1;
        win.w = bounds.2;
        win.h = bounds.3;
        win.stride = bounds.2 * 4;
        win.mapped = true;
        win.presented = true;
        server.windows.insert(key, win);
        server.order.push(key);
    }

    #[test]
    fn status_slots_span_clients_and_resist_stale_flushes() {
        let mut server = temp_server();
        for pid in [10, 20] {
            add_window(&mut server, pid, 1, "item", 25, (-500, 800, 38, 24));
            server.handle_msg(msg(OP_STATUS_ITEM, pid, 1, 1));
        }
        server.handle_msg(msg(OP_STATUS_ITEM, 10, 1, 1));
        assert_eq!(server.windows[&(10, 1)].x, 1242);
        assert_eq!(server.windows[&(20, 1)].x, 1204);
        let mut flush = msg(OP_FLUSH, 10, 1, 0);
        flush.w = 48;
        flush.h = 24;
        server.handle_msg(flush);
        assert_eq!(server.windows[&(10, 1)].x, 1232);
        assert_eq!(server.windows[&(20, 1)].x, 1194);
        server.handle_msg(msg(OP_RELEASE, 10, 1, 0));
        assert_eq!(server.windows[&(20, 1)].x, 1242);
        server.handle_msg(msg(OP_STATUS_ITEM, 20, 1, 0));
        assert!(server.status.is_empty());
    }

    #[test]
    fn visible_windows_use_four_tiers() {
        let mut server = temp_server();
        add_window(&mut server, 10, 100, "Popup", 101, (0, 0, 100, 100));
        add_window(&mut server, 10, 101, "Menubar", 24, (0, 0, 1280, 24));
        add_window(&mut server, 20, 100, "Dock", DOCK_LEVEL, (0, 0, 1280, 800));
        add_window(&mut server, 10, 102, "Normal", 0, (100, 100, 200, 200));
        server.active_pid = Some(10);

        let ordered: Vec<(u32, u32)> = server
            .visible_windows()
            .map(|win| (win.pid, win.wid))
            .collect();
        assert_eq!(ordered, vec![(10, 102), (20, 100), (10, 101), (10, 100)]);
        assert_eq!(server.front_window(), Some((10, 100)));
    }

    #[test]
    fn status_item_overlays_menu_without_taking_keyboard_focus() {
        let mut server = temp_server();
        add_window(&mut server, 10, 100, "Normal", 0, (100, 100, 200, 200));
        add_window(&mut server, 10, 101, "Menubar", 24, (0, 0, 1280, 24));
        add_window(
            &mut server,
            20,
            100,
            "Item",
            a4d_base::STATUS_LEVEL,
            (1242, 0, 38, 24),
        );
        server.active_pid = Some(10);
        assert_eq!(server.visible_windows().last().unwrap().pid, 20);
        assert_eq!(server.front_window(), Some((10, 100)));
    }

    #[test]
    fn dock_transparent_pixels_pass_through_to_window_below() {
        let mut server = temp_server();
        add_window(&mut server, 10, 100, "App", 0, (0, 0, 100, 100));
        add_window(&mut server, 20, 101, "Dock", DOCK_LEVEL, (0, 0, 100, 100));

        let mut buf = memmap2::MmapMut::map_anon(100 * 100 * 4).expect("anon mmap");
        // Mark row 90, col 50 opaque in Dock shelf (alpha = 255).
        let opaque_offset = (90 * 100 + 50) * 4 + 3;
        buf[opaque_offset] = 255;
        server.windows.get_mut(&(20, 101)).unwrap().mmap =
            Some(buf.make_read_only().expect("readonly mmap"));

        assert_eq!(server.window_at(50, 10), Some((10, 100)));
        assert_eq!(server.window_at(50, 90), Some((20, 101)));
    }

    #[test]
    fn activate_pid_raises_target_windows_and_updates_active_pid() {
        let mut server = temp_server();
        add_window(&mut server, 10, 100, "Calculator", 0, (100, 100, 200, 200));
        add_window(&mut server, 20, 100, "Finder", 0, (100, 100, 400, 400));
        add_window(&mut server, 30, 101, "Dock", DOCK_LEVEL, (0, 0, 1280, 800));
        server.active_pid = Some(20);

        let changed = server.handle_msg(msg(OP_ACTIVATE_PID, 30, 0, 10));
        assert!(changed);
        assert_eq!(server.active_pid, Some(10));
        assert_eq!(server.front_window(), Some((10, 100)));
        assert_eq!(server.front_window_for(20), Some((20, 100)));
    }

    #[test]
    fn ui_element_pid_is_not_activated_by_its_first_flush() {
        let mut server = temp_server();
        server.active_pid = Some(20);
        assert!(!server.handle_msg(msg(OP_APP_POLICY, 30, 0, APP_POLICY_UI_ELEMENT)));
        for (pid, wid) in [(30, 100), (40, 100)] {
            let mut create = msg(OP_CREATE, pid, wid, 0);
            create.w = 38;
            create.h = 24;
            server.handle_msg(create);
            let mut flush = msg(OP_FLUSH, pid, wid, 0);
            flush.w = 38;
            flush.h = 24;
            server.handle_msg(flush);
            if pid == 30 {
                assert_eq!(server.active_pid, Some(20));
            }
        }
        // A regular pid still activates on its first flush.
        assert_eq!(server.active_pid, Some(40));
    }
}
