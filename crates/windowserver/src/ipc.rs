use a4d_base::spaces::{Error as SpaceError, MAX_PAYLOAD_LEN};
use a4d_base::{
    APP_POLICY_UI_ELEMENT, AQUA_MAGIC, AquaIpcMsg, BYTES_PER_PIXEL, DisplayConfig, FRAME_LEN,
    OP_ACTIVATE_PID, OP_APP_ACTIVATE, OP_APP_POLICY, OP_CONNECT, OP_CREATE, OP_DOCK_BOUNDS,
    OP_FLUSH, OP_KEYBOARD_LAYOUT, OP_LEVEL, OP_MOVE, OP_ORDER, OP_POINTER_MOTION, OP_POINTER_STATE,
    OP_RELEASE, OP_REPLY, OP_REPLY_FRAME, OP_SCREENSHOT, OP_SHAPE, OP_SPACES, OP_SPACES_REPLY,
    OP_STATUS_FRAME, OP_STATUS_ITEM, OP_TITLE, OP_WINDOW_AT, OP_WINDOW_BOUNDS, OP_WINDOW_METADATA,
    OP_WINDOW_OPACITY, OP_WINDOW_RESOLUTION, OP_WINDOW_TAGS, SCREENSHOT_CURSOR, SCREENSHOT_OUTPUT,
    STATUS_LEVEL, WINDOW_OPAQUE, WINDOW_ORDERED, backing_path,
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
const WINDOW_LIMIT: usize = 64;

pub struct AquaWindow {
    pub pid: u32,
    pub wid: u32,
    owner: u32,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub stride: u32,
    pub level: i32,
    pub mapped: bool,
    ordered: Option<bool>,
    backing_type: i32,
    opaque: bool,
    resolution: f64,
    tags: [u8; 16],
    pub title: String,
    pub dirty: bool,
    pub shm_path: PathBuf,
    pub mmap: Option<Mmap>,
    /// Set by the renderer after the first successful texture import.
    pub presented: bool,
}

impl AquaWindow {
    fn write_bounds(&self, reply: &mut AquaIpcMsg) {
        reply.wid = self.wid;
        reply.x = self.x;
        reply.y = self.y;
        reply.w = self.w;
        reply.h = self.h;
    }

    fn write_metadata(&self, reply: &mut AquaIpcMsg) {
        reply.wid = self.wid;
        reply.x = self.level;
        reply.y = self.backing_type;
        reply.w = u32::from(self.ordered == Some(true)) * WINDOW_ORDERED
            | u32::from(self.opaque) * WINDOW_OPAQUE;
        reply.h = self.owner;
        reply.text[..16].copy_from_slice(&self.tags);
        reply.text[16..].copy_from_slice(&self.resolution.to_le_bytes());
    }

    fn new(pid: u32, wid: u32) -> Self {
        Self {
            pid,
            wid,
            owner: 0,
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            stride: 0,
            level: 0,
            mapped: false,
            ordered: None,
            backing_type: 2,
            opaque: true,
            resolution: 1.0,
            tags: [0; 16],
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
        !self.is_menubar() && !self.is_dock() && self.level != STATUS_LEVEL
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

    fn dock_pixel_bounds(&self, desktop_width: u32, desktop_height: u32) -> Option<[i64; 4]> {
        let pixels = self.mmap.as_ref()?;
        let stride = self.stride as usize;
        if stride == 0 {
            return None;
        }
        let (x, y) = (i64::from(self.x), i64::from(self.y));
        let left = x.max(0);
        let top = y.max(0);
        let right = (x + i64::from(self.w)).min(desktop_width.into());
        let bottom = (y + i64::from(self.h)).min(desktop_height.into());
        if left >= right || top >= bottom {
            return None;
        }
        let bytes_per_pixel = BYTES_PER_PIXEL as usize;
        let columns = (left - x) as usize * bytes_per_pixel..(right - x) as usize * bytes_per_pixel;
        if columns.end > stride {
            return None;
        }

        let mut bounds = [right, bottom, left, top];
        for (row, pixels) in (top..bottom).zip(pixels.chunks_exact(stride).skip((top - y) as usize))
        {
            let mut alphas = pixels[columns.clone()][3..].iter().step_by(bytes_per_pixel);
            if let Some(first) = alphas.position(|&alpha| alpha != 0) {
                let last = alphas
                    .rposition(|&alpha| alpha != 0)
                    .map_or(first, |n| first + 1 + n);
                bounds[0] = bounds[0].min(left + first as i64);
                bounds[1] = bounds[1].min(row);
                bounds[2] = bounds[2].max(left + last as i64 + 1);
                bounds[3] = row + 1;
            }
        }
        (bounds[0] < bounds[2]).then_some(bounds)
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
    id: u32,
    registered: bool,
    pid: Option<u32>,
    buf: Vec<u8>,
    outgoing: VecDeque<([u8; FRAME_LEN], Vec<u8>)>,
    written: usize,
}

impl IpcClient {
    fn push(&mut self, msg: AquaIpcMsg) {
        self.push_payload(msg, Vec::new());
    }

    fn push_payload(&mut self, msg: AquaIpcMsg, payload: Vec<u8>) {
        if self.outgoing.len() >= 256 {
            let _ = self.stream.shutdown(std::net::Shutdown::Both);
            return;
        }
        self.outgoing.push_back((msg.to_bytes(), payload));
    }

    fn flush_input(&mut self) -> io::Result<()> {
        while let Some((frame, payload)) = self.outgoing.front() {
            let remaining = if self.written < FRAME_LEN {
                &frame[self.written..]
            } else {
                &payload[self.written - FRAME_LEN..]
            };
            match self.stream.write(remaining) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => {
                    self.written += n;
                    if self.written == FRAME_LEN + payload.len() {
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
    next_connection: u32,
    next_window: u32,
    pub windows: BTreeMap<WindowKey, AquaWindow>,
    order: Vec<WindowKey>,
    desktop_width: u32,
    desktop_height: u32,
    status: Vec<WindowKey>,
    pub active_pid: Option<u32>,
    seen_pids: HashSet<u32>,
    ui_element_pids: HashSet<u32>,
    layout_sent: HashSet<u32>,
    keyboard_layout: String,
    screenshots: VecDeque<ScreenshotRequest>,
    spaces: crate::space::Model,
    pub(crate) pointer: crate::input::Pointer,
}

impl IpcServer {
    pub fn bind(socket_path: &Path, desktop_width: u32, desktop_height: u32) -> io::Result<Self> {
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
            next_connection: 0x10001,
            next_window: 100,
            windows: BTreeMap::new(),
            order: Vec::new(),
            desktop_width,
            desktop_height,
            status: Vec::new(),
            active_pid: None,
            seen_pids: HashSet::new(),
            ui_element_pids: HashSet::new(),
            layout_sent: HashSet::new(),
            keyboard_layout: "us".to_string(),
            screenshots: VecDeque::new(),
            spaces: crate::space::Model::default(),
            pointer: crate::input::Pointer::default(),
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
                        let Some(next) = self.next_connection.checked_add(1) else {
                            continue;
                        };
                        tracing::info!("client connected (total={})", self.clients.len() + 1);
                        self.clients.push(IpcClient {
                            stream,
                            id: self.next_connection,
                            registered: false,
                            pid: None,
                            buf: Vec::with_capacity(256),
                            outgoing: VecDeque::new(),
                            written: 0,
                        });
                        self.next_connection = next;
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
                        let client = &mut self.clients[i];
                        client.buf.extend_from_slice(&tmp[..n]);
                        let mut consumed = 0;
                        while let Some(frame) = client.buf.get(consumed..consumed + FRAME_LEN) {
                            let msg = AquaIpcMsg::from_bytes(frame.try_into().unwrap());
                            let payload_len = if msg.magic == AQUA_MAGIC && msg.op == OP_SPACES {
                                msg.w as usize
                            } else {
                                0
                            };
                            if payload_len > MAX_PAYLOAD_LEN {
                                disconnected = true;
                                break;
                            }
                            let end = consumed + FRAME_LEN + payload_len;
                            let Some(payload) = client.buf.get(consumed + FRAME_LEN..end) else {
                                break;
                            };
                            consumed = end;
                            if msg.magic != AQUA_MAGIC || msg.pid == 0 {
                                continue;
                            }
                            let pid = client.pid.get_or_insert(msg.pid);
                            if *pid == msg.pid {
                                msgs.push((client.id, msg, payload.to_vec()));
                            }
                        }
                        client.buf.drain(..consumed);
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
                let client = self.clients.remove(i);
                if let Some(pid) = client.pid {
                    closed.push((client.id, pid));
                }
                tracing::info!("client disconnected (remaining={})", self.clients.len());
            } else {
                i += 1;
            }
        }

        for (id, pid) in closed {
            let count = self.windows.len();
            self.windows.retain(|_, win| {
                if win.owner == id {
                    self.spaces.forget_window(win.wid);
                    false
                } else {
                    true
                }
            });
            if self.windows.len() != count {
                self.order.retain(|key| self.windows.contains_key(key));
                self.status.retain(|key| self.windows.contains_key(key));
                self.layout_status(None);
                changed = true;
            }
            if !self.clients.iter().any(|client| client.pid == Some(pid)) {
                self.ui_element_pids.remove(&pid);
                self.seen_pids.remove(&pid);
                self.layout_sent.remove(&pid);
                if self.active_pid == Some(pid) {
                    self.active_pid = None;
                    if let Some((next, _)) = self.front_window() {
                        self.activate(next);
                    }
                    changed = true;
                }
            }
        }
        for (id, msg, payload) in msgs {
            if let Some(index) = self.clients.iter().position(|client| client.id == id) {
                changed |= self.handle_peer(index, msg, &payload);
            }
        }
        changed
    }

    fn handle_peer(&mut self, index: usize, mut msg: AquaIpcMsg, payload: &[u8]) -> bool {
        let client = &self.clients[index];
        let id = client.id;
        let registered = client.registered;
        let mut reply = AquaIpcMsg {
            pid: msg.pid,
            seq: msg.seq,
            ..AquaIpcMsg::new(OP_REPLY)
        };
        let mut changed = false;
        match msg.op {
            OP_SPACES if msg.seq != 0 => {
                let result = if registered {
                    crate::space::dispatch(&mut self.spaces, payload)
                } else {
                    Err(SpaceError::Transport)
                };
                reply.op = OP_SPACES_REPLY;
                let payload = match result {
                    Ok(payload) => payload,
                    Err(error) => {
                        reply.arg0 = error as i32;
                        Vec::new()
                    }
                };
                reply.w = payload.len() as u32;
                let client = &mut self.clients[index];
                client.push_payload(reply, payload);
                let _ = client.flush_input();
                return false;
            }
            OP_CONNECT if msg.seq != 0 => {
                self.clients[index].registered = true;
                reply.w = id;
                DisplayConfig {
                    width: self.desktop_width,
                    height: self.desktop_height,
                    refresh_hz: 60,
                }
                .write(&mut reply);
            }
            OP_CREATE if registered && msg.seq != 0 && msg.wid == 0 => {
                if self.windows.values().filter(|win| win.owner == id).count() >= WINDOW_LIMIT {
                    reply.arg0 = 1000;
                } else if let Some(next) = self.next_window.checked_add(1) {
                    msg.wid = self.next_window;
                    self.next_window = next;
                    changed = self.handle_msg(msg);
                    let win = self
                        .windows
                        .get_mut(&(msg.pid, msg.wid))
                        .expect("created window");
                    win.owner = id;
                    win.write_bounds(&mut reply);
                } else {
                    reply.arg0 = 1000;
                }
            }
            OP_WINDOW_BOUNDS | OP_WINDOW_METADATA if registered && msg.seq != 0 => {
                if let Some(win) = self.windows.values().find(|win| win.wid == msg.wid) {
                    if msg.op == OP_WINDOW_BOUNDS {
                        win.write_bounds(&mut reply);
                    } else {
                        win.write_metadata(&mut reply);
                    }
                } else {
                    reply.arg0 = 1000;
                }
            }
            OP_WINDOW_AT if registered && msg.seq != 0 => {
                if let Some(key) = self.window_at(msg.x, msg.y) {
                    let win = &self.windows[&key];
                    reply.wid = win.wid;
                    reply.w = win.owner;
                    reply.x = win.x;
                    reply.y = win.y;
                }
            }
            OP_POINTER_STATE if registered && msg.seq != 0 => {
                (reply.x, reply.y) = self.pointer.position;
                self.pointer.snapshot(None).write(&mut reply);
            }
            OP_DOCK_BOUNDS if registered && msg.seq != 0 => self.write_dock_bounds(&mut reply),
            OP_APP_POLICY | OP_ACTIVATE_PID | OP_SCREENSHOT => return self.handle_msg(msg),
            OP_SHAPE | OP_MOVE if registered && msg.seq != 0 => {
                let key = (msg.pid, msg.wid);
                if self.windows.get(&key).is_some_and(|win| win.owner == id) {
                    changed = self.handle_msg(msg);
                    reply.op = OP_REPLY_FRAME;
                    self.windows[&key].write_bounds(&mut reply);
                } else {
                    reply.arg0 = 1000;
                }
            }
            OP_ORDER | OP_TITLE | OP_FLUSH | OP_RELEASE | OP_LEVEL | OP_STATUS_ITEM
            | OP_WINDOW_OPACITY | OP_WINDOW_RESOLUTION | OP_WINDOW_TAGS
                if self
                    .windows
                    .get(&(msg.pid, msg.wid))
                    .is_some_and(|win| win.owner == id) =>
            {
                return self.handle_msg(msg);
            }
            _ => return false,
        }
        let client = &mut self.clients[index];
        client.push(reply);
        let _ = client.flush_input();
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

    fn write_dock_bounds(&self, reply: &mut AquaIpcMsg) {
        // The Dock's window can cover the desktop. Only its visible pixels
        // occupy screen space, just as only those pixels receive clicks.
        let bounds = self
            .visible_windows()
            .filter(|win| win.is_dock())
            .filter_map(|win| win.dock_pixel_bounds(self.desktop_width, self.desktop_height))
            .reduce(|[l, t, r, b], [left, top, right, bottom]| {
                [l.min(left), t.min(top), r.max(right), b.max(bottom)]
            });
        if let Some([left, top, right, bottom]) = bounds {
            (reply.x, reply.y) = (left as i32, top as i32);
            (reply.w, reply.h) = ((right - left) as u32, (bottom - top) as u32);
        } else {
            reply.y = self.desktop_height as i32;
            reply.w = self.desktop_width;
        }
        // Big Sur's bottom Dock orientation, with no special reason.
        reply.text[..4].copy_from_slice(&2i32.to_le_bytes());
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
        let mut msg = msg;
        // Status slots and shapes in window coordinates keep the current origin.
        if (status || (msg.op == OP_SHAPE && msg.arg0 != 0))
            && let Some(win) = self.windows.get(&key)
        {
            msg.x = win.x;
            msg.y = win.y;
        }
        let resized = status
            && matches!(msg.op, OP_CREATE | OP_SHAPE)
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
                if register && let Some(win) = self.windows.get_mut(&key) {
                    win.level = STATUS_LEVEL;
                }
                self.layout_status(register.then_some(key));
                self.order_window(key, i32::from(register), 0);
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
                let place = |pos: i32, extent: u32| {
                    if (0..i64::from(extent)).contains(&i64::from(pos)) {
                        pos
                    } else {
                        120
                    }
                };
                let win = self
                    .windows
                    .entry(key)
                    .or_insert_with(|| AquaWindow::new(msg.pid, msg.wid));
                win.x = place(msg.x, self.desktop_width);
                win.y = place(msg.y, self.desktop_height);
                win.w = msg.w;
                win.h = msg.h;
                win.backing_type = if msg.arg0 == 0 { 2 } else { msg.arg0 };
                tracing::info!(
                    "OP_CREATE pid={} wid={} pos=({},{}) size={}x{}",
                    msg.pid,
                    msg.wid,
                    win.x,
                    win.y,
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
                self.order_window(key, msg.arg0, msg.w);
                true
            }
            OP_TITLE => {
                let win = self
                    .windows
                    .entry(key)
                    .or_insert_with(|| AquaWindow::new(msg.pid, msg.wid));
                win.title = msg.text_str();
                // Mark the extra before its first frame and before AppKit's
                // later status-slot registration can identify it.
                if msg.arg0 != 0 || win.title.starts_with("com.apple.menuextra.") {
                    win.level = STATUS_LEVEL;
                }
                tracing::info!(
                    "OP_TITLE pid={} wid={} title=\"{}\"",
                    msg.pid,
                    msg.wid,
                    win.title
                );
                true
            }
            OP_FLUSH => {
                let Some(win) = self.windows.get_mut(&key) else {
                    return false;
                };
                // Geometry comes from create, move and shape requests. A
                // frame produced before a resize cannot resize the window back.
                if (win.w, win.h) != (msg.w, msg.h) {
                    return false;
                }
                if win.mmap.is_none() {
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
                win.stride = if msg.arg0 > 0 {
                    msg.arg0 as u32
                } else {
                    msg.w * BYTES_PER_PIXEL
                };
                win.dirty = true;
                if win.w > 0 && win.h > 0 && win.ordered != Some(false) {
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
                if self.windows.remove(&key).is_some() {
                    self.spaces.forget_window(msg.wid);
                }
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
                    win.level = if status { STATUS_LEVEL } else { msg.arg0 };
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
            OP_WINDOW_OPACITY | OP_WINDOW_RESOLUTION | OP_WINDOW_TAGS => {
                let Some(win) = self.windows.get_mut(&key) else {
                    return false;
                };
                match msg.op {
                    OP_WINDOW_OPACITY => win.opaque = msg.arg0 != 0,
                    OP_WINDOW_RESOLUTION => {
                        let resolution = f64::from_le_bytes(msg.text[..8].try_into().unwrap());
                        if resolution > 0.0 {
                            win.resolution = resolution;
                        }
                    }
                    OP_WINDOW_TAGS => {
                        for (tag, mask) in win.tags.iter_mut().zip(msg.text) {
                            if msg.arg0 != 0 {
                                *tag &= !mask;
                            } else {
                                *tag |= mask;
                            }
                        }
                    }
                    _ => unreachable!(),
                }
                false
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

    fn order_window(&mut self, key: WindowKey, place: i32, relative_to: u32) {
        let Some(win) = self.windows.get_mut(&key) else {
            return;
        };
        win.mapped = place != 0;
        win.ordered = Some(win.mapped);
        let activates = win.mapped && win.is_focusable();
        self.order.retain(|&item| item != key);
        let relative = self.order.iter().position(|&(_, wid)| wid == relative_to);
        let index = match (place, relative) {
            (2, _) => self.order.len(),
            (place, Some(index)) if place > 0 => index + 1,
            (_, Some(index)) => index,
            (place, None) if place < 0 => 0,
            _ => self.order.len(),
        };
        self.order.insert(index, key);
        let (pid, wid) = key;
        tracing::info!(pid, wid, place, "OP_ORDER");
        self.note_launch(pid, activates);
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
        if let Some(win) = self.windows.get(&target)
            && let Some(client) = self
                .clients
                .iter_mut()
                .find(|client| client.id == win.owner)
        {
            Self::queue_for(client, target.0, msg);
        }
    }

    fn queue(&mut self, pid: u32, msg: AquaIpcMsg) {
        let Some(client) = self.clients.iter_mut().find(|c| c.pid == Some(pid)) else {
            return;
        };
        Self::queue_for(client, pid, msg);
    }

    fn queue_for(client: &mut IpcClient, pid: u32, mut msg: AquaIpcMsg) {
        msg.pid = pid;
        if msg.op == OP_POINTER_MOTION && client.outgoing.len() > usize::from(client.written != 0) {
            if let Some((frame, _)) = client.outgoing.back_mut() {
                if AquaIpcMsg::from_bytes(frame).op == OP_POINTER_MOTION {
                    *frame = msg.to_bytes();
                    return;
                }
            }
        }
        client.push(msg);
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
        temp_server_with_size(1280, 800)
    }

    fn temp_server_with_size(width: u32, height: u32) -> IpcServer {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("a4d-ipc-test-{}-{id}.sock", std::process::id()));
        IpcServer::bind(&path, width, height).expect("bind test ipc socket")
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

    fn exchange(
        server: &mut IpcServer,
        client: &mut UnixStream,
        mut req: AquaIpcMsg,
    ) -> AquaIpcMsg {
        let seq = 42;
        req.seq = seq;
        client.write_all(&req.to_bytes()).unwrap();
        server.poll();
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(1)))
            .unwrap();
        loop {
            let mut frame = [0; FRAME_LEN];
            client.read_exact(&mut frame).unwrap();
            let reply = AquaIpcMsg::from_bytes(&frame);
            if matches!(reply.op, OP_REPLY | OP_REPLY_FRAME) {
                assert_eq!((reply.seq, reply.pid), (seq, req.pid));
                return reply;
            }
        }
    }

    fn exchange_space<T: a4d_base::spaces::ReplyValue>(
        server: &mut IpcServer,
        client: &mut UnixStream,
        pid: u32,
        request: a4d_base::spaces::Request,
    ) -> Result<T, SpaceError> {
        let payload = a4d_base::spaces::encode(&request).unwrap();
        let mut header = msg(OP_SPACES, pid, 0, 0);
        header.seq = 43;
        header.w = payload.len() as u32;
        client.write_all(&header.to_bytes()).unwrap();
        // Exercise a header and partial payload arriving before the rest.
        let split = payload.len() / 2;
        client.write_all(&payload[..split]).unwrap();
        server.poll();
        client.write_all(&payload[split..]).unwrap();
        server.poll();

        let mut frame = [0; FRAME_LEN];
        client.read_exact(&mut frame).unwrap();
        let reply = AquaIpcMsg::from_bytes(&frame);
        assert_eq!((reply.op, reply.seq, reply.pid), (OP_SPACES_REPLY, 43, pid));
        let mut payload = vec![0; reply.w as usize];
        client.read_exact(&mut payload).unwrap();
        if reply.arg0 != 0 {
            return Err(SpaceError::from_status(reply.arg0));
        }
        a4d_base::spaces::decode(&payload)
    }

    #[test]
    fn app_sockets_share_spaces_and_see_updates_from_other_clients() {
        use a4d_base::spaces::{
            ManagedDisplay as Layout, Request::*, TYPE_FULLSCREEN, TYPE_SYSTEM,
        };

        let mut server = temp_server();
        let mut a = UnixStream::connect(&server.socket_path).unwrap();
        let mut b = UnixStream::connect(&server.socket_path).unwrap();
        assert_ne!(
            exchange(&mut server, &mut a, msg(OP_CONNECT, 10, 0, 0)).w,
            exchange(&mut server, &mut b, msg(OP_CONNECT, 20, 0, 0)).w,
        );

        let space: u64 = exchange_space(&mut server, &mut a, 10, Create(TYPE_SYSTEM)).unwrap();
        let ids: Vec<u64> = exchange_space(&mut server, &mut b, 20, List(7)).unwrap();
        assert_eq!(ids, [1, space]);

        let name = "Shared Space 🪟".repeat(100);
        assert_eq!(
            exchange_space(
                &mut server,
                &mut b,
                20,
                SetName {
                    space,
                    name: Some(name.clone())
                }
            ),
            Ok(())
        );
        assert_eq!(
            exchange_space(&mut server, &mut a, 10, Name(space)),
            Ok(Some(name))
        );
        assert_eq!(
            exchange_space(&mut server, &mut a, 10, SetLevel { space, level: -3 }),
            Ok(())
        );
        assert_eq!(
            exchange_space(&mut server, &mut b, 20, Level(space)),
            Ok(-3)
        );
        assert_eq!(
            exchange_space(&mut server, &mut a, 10, AddOwner { space, owner: 42 }),
            Ok(())
        );
        assert_eq!(
            exchange_space(&mut server, &mut b, 20, Owners(space)),
            Ok(vec![42_u32])
        );

        let fullscreen: u64 =
            exchange_space(&mut server, &mut b, 20, Create(TYPE_FULLSCREEN)).unwrap();
        let layout: Layout = exchange_space(&mut server, &mut a, 10, ManagedDisplay).unwrap();
        assert_eq!(
            layout
                .spaces
                .iter()
                .map(|record| record.id)
                .collect::<Vec<_>>(),
            [1, fullscreen]
        );
        assert_eq!(
            exchange_space(
                &mut server,
                &mut b,
                20,
                SetCurrent {
                    display: layout.identifier.to_ascii_lowercase(),
                    space: fullscreen,
                }
            ),
            Ok(())
        );
        let updated: Layout = exchange_space(&mut server, &mut a, 10, ManagedDisplay).unwrap();
        assert_eq!(updated.current, layout.spaces[1]);

        drop(a);
        server.poll();
        assert_eq!(
            exchange_space(&mut server, &mut b, 20, List(7)),
            Ok(vec![1, space, fullscreen])
        );
        assert_eq!(
            exchange_space(&mut server, &mut b, 20, Destroy(space)),
            Ok(())
        );
        assert_eq!(
            exchange_space::<()>(&mut server, &mut b, 20, Destroy(space)),
            Err(SpaceError::UnknownSpace)
        );
        assert_eq!(
            exchange_space(&mut server, &mut b, 20, Destroy(fullscreen)),
            Ok(())
        );
        assert_eq!(exchange_space(&mut server, &mut b, 20, Current), Ok(1_u64));
    }

    #[test]
    fn app_sockets_share_pointer_position_and_buttons_without_a_window() {
        use crate::input::InputRouter;
        use a4d_base::input::InputSnapshot;

        let mut server = temp_server();
        let mut a = UnixStream::connect(&server.socket_path).unwrap();
        let mut b = UnixStream::connect(&server.socket_path).unwrap();
        exchange(&mut server, &mut a, msg(OP_CONNECT, 10, 0, 0));
        exchange(&mut server, &mut b, msg(OP_CONNECT, 20, 0, 0));
        let mut input = InputRouter::new(false);
        input.set_pointer(&mut server, (640, 400));
        input.motion_to(&mut server, (150, 200));
        let first = exchange(&mut server, &mut a, msg(OP_POINTER_STATE, 10, 0, 0));
        let time = InputSnapshot::read(&first).timestamp_ns;
        assert_eq!((first.x, first.y), (150, 200));
        assert_ne!(time, 0);
        input.pointer_button(&mut server, 0x111, true, time + 1);
        input.pointer_button(&mut server, 0x112, true, time + 2);
        input.pointer_button(&mut server, 0x111, false, time + 3);
        for (client, pid) in [(&mut a, 10), (&mut b, 20)] {
            let reply = exchange(&mut server, client, msg(OP_POINTER_STATE, pid, 0, 0));
            assert_eq!((reply.x, reply.y, reply.arg0), (150, 200, 0));
            let state = InputSnapshot::read(&reply);
            assert_eq!(state.timestamp_ns, time + 3);
            assert!(state.is_pressed(2));
            assert!(!state.is_pressed(1));
        }
        input.release_all(&mut server);
        let reply = exchange(&mut server, &mut b, msg(OP_POINTER_STATE, 20, 0, 0));
        assert_eq!(InputSnapshot::read(&reply).buttons, 0);
    }

    #[test]
    fn app_sockets_query_each_others_windows_and_owners() {
        let mut server = temp_server();
        let mut a = UnixStream::connect(&server.socket_path).unwrap();
        let mut b = UnixStream::connect(&server.socket_path).unwrap();
        let a_id = exchange(&mut server, &mut a, msg(OP_CONNECT, 10, 0, 0)).w;
        let b_id = exchange(&mut server, &mut b, msg(OP_CONNECT, 20, 0, 0)).w;
        assert_ne!(a_id, b_id);
        let mut create = msg(OP_CREATE, 10, 0, 0);
        create.w = 50;
        create.h = 40;
        let a_win = exchange(&mut server, &mut a, create).wid;
        create.pid = 20;
        let b_win = exchange(&mut server, &mut b, create).wid;
        assert_ne!(a_win, b_win);

        for (pid, wid, x) in [(10, a_win, 100), (20, b_win, 200)] {
            let client = if pid == 10 { &mut a } else { &mut b };
            let mut movement = msg(OP_MOVE, pid, wid, 0);
            movement.x = x;
            let moved = exchange(&mut server, client, movement);
            assert_eq!((moved.op, moved.x, moved.w), (OP_REPLY_FRAME, x, 50));
            // Simulate a frame carrying the window's old origin.
            let mut flush = msg(OP_FLUSH, pid, wid, 0);
            flush.w = 50;
            flush.h = 40;
            client.write_all(&flush.to_bytes()).unwrap();
            let rect = exchange(&mut server, client, msg(OP_WINDOW_BOUNDS, pid, wid, 0));
            assert_eq!((rect.x, rect.w, rect.h), (x, 50, 40));
            // The renderer sets this after importing a texture.
            server.windows.get_mut(&(pid, wid)).unwrap().presented = true;
        }

        for (client, pid, wid, owner, x) in [
            (&mut a, 10, b_win, b_id, 200),
            (&mut b, 20, a_win, a_id, 100),
        ] {
            let bounds = exchange(&mut server, client, msg(OP_WINDOW_BOUNDS, pid, wid, 0));
            assert_eq!(
                (bounds.arg0, bounds.wid, bounds.x, bounds.w),
                (0, wid, x, 50)
            );
            let mut hit = msg(OP_WINDOW_AT, pid, 0, 0);
            hit.x = x + 10;
            hit.y = 10;
            let hit = exchange(&mut server, client, hit);
            assert_eq!((hit.arg0, hit.wid, hit.w, hit.x), (0, wid, owner, x));
        }

        a.write_all(&msg(OP_RELEASE, 10, a_win, 0).to_bytes())
            .unwrap();
        let released = exchange(&mut server, &mut a, msg(OP_WINDOW_BOUNDS, 10, a_win, 0));
        assert_ne!(released.arg0, 0);
        drop(b);
        let missing = exchange(&mut server, &mut a, msg(OP_WINDOW_BOUNDS, 10, b_win, 0));
        assert_ne!(missing.arg0, 0);
        let mut hit = msg(OP_WINDOW_AT, 10, 0, 0);
        hit.x = 210;
        let empty = exchange(&mut server, &mut a, hit);
        assert_eq!((empty.arg0, empty.wid, empty.w), (0, 0, 0));
    }

    #[test]
    fn server_owns_window_metadata_and_placement() {
        let mut server = temp_server();
        let mut owner = UnixStream::connect(&server.socket_path).unwrap();
        let mut observer = UnixStream::connect(&server.socket_path).unwrap();
        let owner_id = exchange(&mut server, &mut owner, msg(OP_CONNECT, 10, 0, 0)).w;
        exchange(&mut server, &mut observer, msg(OP_CONNECT, 20, 0, 0));
        let created = exchange(
            &mut server,
            &mut owner,
            AquaIpcMsg {
                x: -1,
                y: 800,
                w: 50,
                h: 40,
                ..msg(OP_CREATE, 10, 0, 3)
            },
        );
        let wid = created.wid;
        assert_eq!((created.x, created.y), (120, 120));
        let shape = exchange(
            &mut server,
            &mut owner,
            AquaIpcMsg {
                x: 700,
                y: 600,
                w: 60,
                h: 30,
                ..msg(OP_SHAPE, 10, wid, 1)
            },
        );
        assert_eq!((shape.x, shape.y, shape.w, shape.h), (120, 120, 60, 30));

        let mut resolution = msg(OP_WINDOW_RESOLUTION, 10, wid, 0);
        resolution.text[..8].copy_from_slice(&1.5f64.to_le_bytes());
        let mut set_tags = msg(OP_WINDOW_TAGS, 10, wid, 0);
        set_tags.text[0] = 0b110;
        set_tags.text[15] = 0xff;
        let mut clear_tags = msg(OP_WINDOW_TAGS, 10, wid, 1);
        clear_tags.text[0] = 0b010;
        for request in [
            msg(OP_LEVEL, 10, wid, 10),
            msg(OP_ORDER, 10, wid, 1),
            msg(OP_WINDOW_OPACITY, 10, wid, 0),
            resolution,
            set_tags,
            clear_tags,
        ] {
            owner.write_all(&request.to_bytes()).unwrap();
        }
        server.poll();

        // The other connection can inspect the window, but cannot mutate it.
        observer
            .write_all(&msg(OP_WINDOW_OPACITY, 20, wid, 1).to_bytes())
            .unwrap();
        let denied = exchange(&mut server, &mut observer, msg(OP_MOVE, 20, wid, 0));
        assert_ne!(denied.arg0, 0);
        let query = msg(OP_WINDOW_METADATA, 20, wid, 0);
        let meta = exchange(&mut server, &mut observer, query);
        assert_eq!(
            (meta.wid, meta.x, meta.y, meta.w, meta.h),
            (wid, 10, 3, WINDOW_ORDERED, owner_id)
        );
        assert_eq!(
            meta.text[..16],
            [4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255]
        );
        assert_eq!(meta.text[16..], 1.5f64.to_le_bytes());

        owner
            .write_all(&msg(OP_STATUS_ITEM, 10, wid, 1).to_bytes())
            .unwrap();
        let moved = exchange(&mut server, &mut owner, msg(OP_MOVE, 10, wid, 0));
        assert_eq!((moved.x, moved.y), (1220, 0));
        let status = exchange(&mut server, &mut observer, query);
        assert_eq!((status.x, status.w), (STATUS_LEVEL, WINDOW_ORDERED));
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
        flush.w = 38;
        flush.h = 24;
        let mut shape = msg(OP_SHAPE, 10, 1, 0);
        shape.w = 48;
        shape.h = 24;
        server.handle_msg(shape);
        assert!(!server.handle_msg(flush));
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
    fn clients_share_display_mode_and_visible_dock_bounds() {
        let mut server = temp_server_with_size(1440, 900);
        let mut app = UnixStream::connect(&server.socket_path).unwrap();
        let mut dock = UnixStream::connect(&server.socket_path).unwrap();
        let app_connect = exchange(&mut server, &mut app, msg(OP_CONNECT, 10, 0, 0));
        let dock_connect = exchange(&mut server, &mut dock, msg(OP_CONNECT, 20, 0, 0));
        assert_ne!(app_connect.w, dock_connect.w);
        let display = DisplayConfig {
            width: 1440,
            height: 900,
            refresh_hz: 60,
        };
        assert_eq!(DisplayConfig::read(&app_connect), display);
        assert_eq!(DisplayConfig::read(&dock_connect), display);

        let query = |server: &mut IpcServer, client: &mut UnixStream, pid| {
            let reply = exchange(server, client, msg(OP_DOCK_BOUNDS, pid, 0, 0));
            assert_eq!(reply.arg0, 0);
            assert_eq!(reply.text[..8], [2, 0, 0, 0, 0, 0, 0, 0]);
            (reply.x, reply.y, reply.w, reply.h)
        };
        assert_eq!(query(&mut server, &mut app, 10), (0, 900, 1440, 0));
        add_window(&mut server, 20, 101, "Dock", DOCK_LEVEL, (30, 896, 10, 6));
        let window = server.windows.get_mut(&(20, 101)).unwrap();
        window.stride = 48;
        let mut pixels = memmap2::MmapMut::map_anon(48 * 6).unwrap();
        pixels[3] = 255;
        pixels[7] = 40;
        pixels[3 * 48 + 5 * 4 + 3] = 255;
        pixels[3 * 48 + 11 * 4 + 3] = 255; // Row padding.
        pixels[4 * 48 + 9 * 4 + 3] = 255; // Below the desktop.
        window.mmap = Some(pixels.make_read_only().unwrap());
        assert_eq!(query(&mut server, &mut app, 10), (30, 896, 6, 4));
        assert_eq!(query(&mut server, &mut dock, 20), (30, 896, 6, 4));

        server.order_window((20, 101), 0, 0);
        assert_eq!(query(&mut server, &mut app, 10), (0, 900, 1440, 0));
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
