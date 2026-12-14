use a4d_base::spaces::{Error as SpaceError, MAX_PAYLOAD_LEN};
use a4d_base::{
    AQUA_MAGIC, AquaIpcMsg, BYTES_PER_PIXEL, DisplayConfig, FRAME_LEN, STATUS_LEVEL, backing_path,
    protocol::{
        AppPolicy, ClientMessage, Connected, DockBounds, Geometry, Hit, InputAction, InputEvent,
        Metadata, PointerState, Rect, Reply, ServerMessage,
    },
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
    fn geometry(&self) -> Geometry {
        Geometry {
            wid: self.wid,
            rect: Rect {
                x: self.x,
                y: self.y,
                width: self.w,
                height: self.h,
            },
        }
    }

    fn metadata(&self) -> Metadata {
        Metadata {
            wid: self.wid,
            level: self.level,
            backing_type: self.backing_type,
            ordered: self.ordered == Some(true),
            opaque: self.opaque,
            owner: self.owner,
            tags: self.tags,
            resolution: self.resolution,
        }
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

/// A parsed screenshot request waiting for the renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenshotRequest {
    pub pid: u32,
    pub seq: u32,
    pub name: String,
    pub cursor: bool,
    pub output: bool,
}

impl ScreenshotRequest {
    pub fn wants_cursor(&self) -> bool {
        self.cursor
    }

    pub fn wants_output(&self) -> bool {
        self.output
    }
}

struct Outgoing {
    frame: [u8; FRAME_LEN],
    payload: Vec<u8>,
    /// Pointer motion, which a newer motion event may replace while unsent.
    motion: bool,
}

struct IpcClient {
    stream: UnixStream,
    id: u32,
    registered: bool,
    pid: Option<u32>,
    buf: Vec<u8>,
    outgoing: VecDeque<Outgoing>,
    written: usize,
}

impl IpcClient {
    fn push(&mut self, pid: u32, message: &ServerMessage) {
        self.push_payload(pid, message, Vec::new());
    }

    fn push_payload(&mut self, pid: u32, message: &ServerMessage, payload: Vec<u8>) {
        if self.outgoing.len() >= 256 {
            let _ = self.stream.shutdown(std::net::Shutdown::Both);
            return;
        }
        self.outgoing.push_back(Outgoing {
            frame: message.encode(pid).to_bytes(),
            payload,
            motion: is_motion(message),
        });
    }

    fn flush_input(&mut self) -> io::Result<()> {
        while let Some(Outgoing { frame, payload, .. }) = self.outgoing.front() {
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

fn is_motion(message: &ServerMessage) -> bool {
    matches!(
        message,
        ServerMessage::Input(InputEvent {
            action: InputAction::Motion,
            ..
        })
    )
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
                            let header = AquaIpcMsg::from_bytes(frame.try_into().unwrap());
                            let message = ClientMessage::decode(&header);
                            let payload_len = match message {
                                Some(ClientMessage::Spaces { len }) => len as usize,
                                _ => 0,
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
                            if header.magic != AQUA_MAGIC || header.pid == 0 {
                                continue;
                            }
                            let pid = client.pid.get_or_insert(header.pid);
                            if *pid == header.pid
                                && let Some(message) = message
                            {
                                msgs.push((client.id, header, message, payload.to_vec()));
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
        for (id, header, message, payload) in msgs {
            if let Some(index) = self.clients.iter().position(|client| client.id == id) {
                changed |= self.handle_peer(index, header.pid, header.seq, message, &payload);
            }
        }
        changed
    }

    fn handle_peer(
        &mut self,
        index: usize,
        pid: u32,
        seq: u32,
        mut message: ClientMessage,
        payload: &[u8],
    ) -> bool {
        use ClientMessage as C;
        let client = &self.clients[index];
        let id = client.id;
        let registered = client.registered;
        // Replies need a sequence number, and most requests a registered socket.
        let request = registered && seq != 0;
        let owned = self
            .windows
            .get(&(pid, message.wid()))
            .is_some_and(|win| win.owner == id);
        let mut changed = false;
        let reply = match message {
            C::Spaces { .. } if seq != 0 => {
                let result = if registered {
                    crate::space::dispatch(&mut self.spaces, payload)
                } else {
                    Err(SpaceError::Transport)
                };
                let (status, payload) = match result {
                    Ok(payload) => (0, payload),
                    Err(error) => (error as i32, Vec::new()),
                };
                let reply = ServerMessage::SpacesReply {
                    seq,
                    status,
                    len: payload.len() as u32,
                };
                let client = &mut self.clients[index];
                client.push_payload(pid, &reply, payload);
                let _ = client.flush_input();
                return false;
            }
            C::Connect if seq != 0 => {
                self.clients[index].registered = true;
                let connected = Connected {
                    connection: id,
                    display: DisplayConfig {
                        width: self.desktop_width,
                        height: self.desktop_height,
                        refresh_hz: 60,
                    },
                };
                ServerMessage::Reply(Reply::new(seq, &connected))
            }
            C::Create { wid: 0, .. } if request => {
                let full =
                    self.windows.values().filter(|win| win.owner == id).count() >= WINDOW_LIMIT;
                match self.next_window.checked_add(1).filter(|_| !full) {
                    Some(next) => {
                        let assigned = self.next_window;
                        self.next_window = next;
                        if let C::Create { wid, .. } = &mut message {
                            *wid = assigned;
                        }
                        changed = self.handle_msg(pid, seq, message);
                        let win = self
                            .windows
                            .get_mut(&(pid, assigned))
                            .expect("created window");
                        win.owner = id;
                        ServerMessage::Reply(Reply::new(seq, &win.geometry()))
                    }
                    None => ServerMessage::Reply(Reply::failed(seq)),
                }
            }
            C::WindowBounds { wid } | C::WindowMetadata { wid } if request => {
                let window = self.windows.values().find(|win| win.wid == wid);
                ServerMessage::Reply(match window {
                    Some(win) if matches!(message, C::WindowBounds { .. }) => {
                        Reply::new(seq, &win.geometry())
                    }
                    Some(win) => Reply::new(seq, &win.metadata()),
                    None => Reply::failed(seq),
                })
            }
            C::WindowAt { x, y } if request => {
                let hit = self.window_at(x, y).map(|key| {
                    let win = &self.windows[&key];
                    Hit {
                        wid: win.wid,
                        owner: win.owner,
                        x: win.x,
                        y: win.y,
                    }
                });
                ServerMessage::Reply(Reply::new(seq, &hit.unwrap_or_default()))
            }
            C::PointerState if request => {
                let state = PointerState {
                    x: self.pointer.position.0,
                    y: self.pointer.position.1,
                    input: self.pointer.snapshot(None),
                };
                ServerMessage::Reply(Reply::new(seq, &state))
            }
            C::DockBounds if request => ServerMessage::Reply(Reply::new(seq, &self.dock_bounds())),
            C::AppPolicy(_) | C::ActivatePid { .. } | C::Screenshot { .. } => {
                return self.handle_msg(pid, seq, message);
            }
            C::Shape { wid, .. } | C::Move { wid, .. } if request => {
                if owned {
                    changed = self.handle_msg(pid, seq, message);
                    let geometry = self.windows[&(pid, wid)].geometry();
                    ServerMessage::FrameReply(Reply::new(seq, &geometry))
                } else {
                    ServerMessage::Reply(Reply::failed(seq))
                }
            }
            C::Order { .. }
            | C::Title { .. }
            | C::Flush { .. }
            | C::Release { .. }
            | C::Level { .. }
            | C::StatusItem { .. }
            | C::WindowOpacity { .. }
            | C::WindowResolution { .. }
            | C::WindowTags { .. }
                if owned =>
            {
                return self.handle_msg(pid, seq, message);
            }
            _ => return false,
        };
        let client = &mut self.clients[index];
        client.push(pid, &reply);
        let _ = client.flush_input();
        changed
    }

    fn send_keyboard_layout(&mut self, pid: u32) {
        tracing::info!(pid, layout = %self.keyboard_layout, "sending keyboard layout");
        let message = ServerMessage::KeyboardLayout {
            name: self.keyboard_layout.clone(),
        };
        self.queue(pid, &message);
    }

    fn dock_bounds(&self) -> DockBounds {
        // The Dock's window can cover the desktop. Only its visible pixels
        // occupy screen space, just as only those pixels receive clicks.
        let bounds = self
            .visible_windows()
            .filter(|win| win.is_dock())
            .filter_map(|win| win.dock_pixel_bounds(self.desktop_width, self.desktop_height))
            .reduce(|[l, t, r, b], [left, top, right, bottom]| {
                [l.min(left), t.min(top), r.max(right), b.max(bottom)]
            });
        let rect = if let Some([left, top, right, bottom]) = bounds {
            Rect {
                x: left as i32,
                y: top as i32,
                width: (right - left) as u32,
                height: (bottom - top) as u32,
            }
        } else {
            Rect {
                x: 0,
                y: self.desktop_height as i32,
                width: self.desktop_width,
                height: 0,
            }
        };
        // Big Sur's bottom Dock orientation, with no special reason.
        DockBounds {
            rect,
            orientation: 2,
            reason: 0,
        }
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
            let frame = win.geometry();
            tracing::info!(
                pid,
                wid,
                x = frame.rect.x,
                width = frame.rect.width,
                "status frame"
            );
            self.queue(pid, &ServerMessage::StatusFrame(frame));
        }
    }

    fn handle_msg(&mut self, pid: u32, seq: u32, mut message: ClientMessage) -> bool {
        use ClientMessage as C;
        if self.layout_sent.insert(pid) {
            self.send_keyboard_layout(pid);
        }
        let wid = message.wid();
        let key = (pid, wid);
        let places = matches!(
            message,
            C::Create { .. }
                | C::Shape { .. }
                | C::Move { .. }
                | C::Order { .. }
                | C::Title { .. }
                | C::Flush { .. }
        );
        if places && !self.windows.contains_key(&key) {
            self.order.push(key);
        }
        let status = self.status.contains(&key);
        // Status slots and shapes in window coordinates keep the current origin.
        if let Some(win) = self.windows.get(&key) {
            match &mut message {
                C::Create { rect, .. } if status => (rect.x, rect.y) = (win.x, win.y),
                C::Shape {
                    rect, keep_origin, ..
                } if status || *keep_origin => (rect.x, rect.y) = (win.x, win.y),
                C::Move { x, y, .. } if status => (*x, *y) = (win.x, win.y),
                _ => {}
            }
        }
        let resized = status
            && match message {
                C::Create { rect, .. } | C::Shape { rect, .. } => self
                    .windows
                    .get(&key)
                    .is_some_and(|w| (w.w, w.h) != (rect.width, rect.height)),
                _ => false,
            };
        let changed = match message {
            C::StatusItem {
                registered: register,
                ..
            } => {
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
            C::AppPolicy(policy) => {
                let ui_element = policy == AppPolicy::UiElement;
                tracing::info!(pid, ui_element, "app policy");
                if ui_element {
                    self.ui_element_pids.insert(pid);
                } else {
                    self.ui_element_pids.remove(&pid);
                }
                false
            }
            C::Create {
                rect, backing_type, ..
            } => {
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
                    .or_insert_with(|| AquaWindow::new(pid, wid));
                win.x = place(rect.x, self.desktop_width);
                win.y = place(rect.y, self.desktop_height);
                win.w = rect.width;
                win.h = rect.height;
                win.backing_type = if backing_type == 0 { 2 } else { backing_type };
                tracing::info!(
                    pid,
                    wid,
                    pos = %format_args!("({},{})", win.x, win.y),
                    size = %format_args!("{}x{}", rect.width, rect.height),
                    "window created"
                );
                true
            }
            C::Shape { rect, .. } => {
                let win = self
                    .windows
                    .entry(key)
                    .or_insert_with(|| AquaWindow::new(pid, wid));
                win.x = rect.x;
                win.y = rect.y;
                if win.w != rect.width || win.h != rect.height {
                    win.mmap = None;
                }
                win.w = rect.width;
                win.h = rect.height;
                tracing::info!(
                    pid,
                    wid,
                    pos = %format_args!("({},{})", rect.x, rect.y),
                    size = %format_args!("{}x{}", rect.width, rect.height),
                    "window shaped"
                );
                true
            }
            C::Move { x, y, .. } => {
                let win = self
                    .windows
                    .entry(key)
                    .or_insert_with(|| AquaWindow::new(pid, wid));
                win.x = x;
                win.y = y;
                tracing::info!(pid, wid, pos = %format_args!("({},{})", x, y), "window moved");
                true
            }
            C::Order {
                place, relative_to, ..
            } => {
                self.order_window(key, place, relative_to);
                true
            }
            C::Title {
                title,
                status_popup,
                ..
            } => {
                let win = self
                    .windows
                    .entry(key)
                    .or_insert_with(|| AquaWindow::new(pid, wid));
                win.title = title;
                // Mark the extra before its first frame and before AppKit's
                // later status-slot registration can identify it.
                if status_popup || win.title.starts_with("com.apple.menuextra.") {
                    win.level = STATUS_LEVEL;
                }
                tracing::info!(pid, wid, title = ?win.title, "window titled");
                true
            }
            C::Flush {
                width,
                height,
                stride,
                frame,
                ..
            } => {
                let Some(win) = self.windows.get_mut(&key) else {
                    return false;
                };
                // Geometry comes from create, move and shape requests. A
                // frame produced before a resize cannot resize the window back.
                if (win.w, win.h) != (width, height) {
                    return false;
                }
                if win.mmap.is_none() {
                    if let Ok(file) = File::open(&win.shm_path) {
                        // Keep the read-only mapping so texture uploads can use the
                        // shared pixels directly without copying each frame first.
                        // This relies on the local SkyLight producer keeping the
                        // backing valid while the compositor reads it. A flush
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
                win.stride = if stride > 0 {
                    stride
                } else {
                    width * BYTES_PER_PIXEL
                };
                win.dirty = true;
                if win.w > 0 && win.h > 0 && win.ordered != Some(false) {
                    win.mapped = true;
                }
                tracing::info!(
                    pid,
                    wid,
                    pos = %format_args!("({},{})", win.x, win.y),
                    size = %format_args!("{}x{}", win.w, win.h),
                    stride = win.stride,
                    seq = frame,
                    "window flushed"
                );
                let first = win.mapped && win.is_focusable();
                self.note_launch(pid, first);
                true
            }
            C::Release { .. } => {
                let front = self.active_pid == Some(pid) && self.front_window() == Some(key);
                if self.windows.remove(&key).is_some() {
                    self.spaces.forget_window(wid);
                }
                if status {
                    self.status.retain(|&k| k != key);
                    self.layout_status(None);
                }
                self.order.retain(|&item| item != key);
                tracing::info!(pid, wid, "window released");
                // AppKit can close its last document without disconnecting.
                // Activate the same window owner that will receive the next key.
                if front && let Some((next, _)) = self.front_window() {
                    self.activate(next);
                }
                true
            }
            C::Level { level, .. } => {
                if let Some(win) = self.windows.get_mut(&key) {
                    win.level = if status { STATUS_LEVEL } else { level };
                    tracing::info!(pid, wid, level = win.level, "window level set");
                    true
                } else {
                    false
                }
            }
            C::WindowOpacity { opaque, .. } => {
                if let Some(win) = self.windows.get_mut(&key) {
                    win.opaque = opaque;
                }
                false
            }
            C::WindowResolution { resolution, .. } => {
                if resolution > 0.0
                    && let Some(win) = self.windows.get_mut(&key)
                {
                    win.resolution = resolution;
                }
                false
            }
            C::WindowTags { mask, clear, .. } => {
                if let Some(win) = self.windows.get_mut(&key) {
                    for (tag, mask) in win.tags.iter_mut().zip(mask) {
                        if clear {
                            *tag &= !mask;
                        } else {
                            *tag |= mask;
                        }
                    }
                }
                false
            }
            C::ActivatePid { target } => {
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
                tracing::info!(
                    requester = pid,
                    target,
                    windows = raised.len(),
                    "activation requested"
                );
                if raised.is_empty() {
                    return false;
                }
                self.order.retain(|k| !raised.contains(k));
                self.order.extend(raised);
                self.activate(target);
                true
            }
            C::Screenshot {
                name,
                cursor,
                output,
            } => {
                if crate::screenshot::valid_name(&name) {
                    self.screenshots.push_back(ScreenshotRequest {
                        pid,
                        seq,
                        name,
                        cursor,
                        output,
                    });
                } else {
                    tracing::warn!("screenshot failed name={name:?} error=invalid name");
                    self.reply_screenshot(pid, seq, crate::screenshot::ERR_NAME, (0, 0));
                }
                false
            }
            C::Connect
            | C::WindowBounds { .. }
            | C::WindowAt { .. }
            | C::WindowMetadata { .. }
            | C::Spaces { .. }
            | C::PointerState
            | C::DockBounds => {
                tracing::debug!("unhandled request pid={pid}");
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
        tracing::info!(pid, wid, place, "window ordered");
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
        tracing::info!(pid, ?previous, "app activated");
        if let Some(previous) = previous {
            self.send_app(previous, false);
        }
        self.send_app(pid, true);
        true
    }

    fn send_app(&mut self, pid: u32, active: bool) {
        self.queue(pid, &ServerMessage::AppActivate { active });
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
        let reply = ServerMessage::Screenshot {
            seq,
            code,
            width: size.0,
            height: size.1,
        };
        self.queue(pid, &reply);
        if let Some(client) = self.clients.iter_mut().find(|c| c.pid == Some(pid)) {
            let _ = client.flush_input();
        }
    }

    pub fn send_input(&mut self, target: WindowKey, mut event: InputEvent) {
        event.wid = target.1;
        if let Some(win) = self.windows.get(&target)
            && let Some(client) = self
                .clients
                .iter_mut()
                .find(|client| client.id == win.owner)
        {
            Self::queue_for(client, target.0, &ServerMessage::Input(event));
        }
    }

    fn queue(&mut self, pid: u32, message: &ServerMessage) {
        let Some(client) = self.clients.iter_mut().find(|c| c.pid == Some(pid)) else {
            return;
        };
        Self::queue_for(client, pid, message);
    }

    fn queue_for(client: &mut IpcClient, pid: u32, message: &ServerMessage) {
        if is_motion(message)
            && client.outgoing.len() > usize::from(client.written != 0)
            && let Some(last) = client.outgoing.back_mut()
            && last.motion
        {
            last.frame = message.encode(pid).to_bytes();
            return;
        }
        client.push(pid, message);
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

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn create(wid: u32, width: u32, height: u32) -> ClientMessage {
        ClientMessage::Create {
            wid,
            rect: rect(0, 0, width, height),
            backing_type: 0,
        }
    }

    fn flush(wid: u32, width: u32, height: u32) -> ClientMessage {
        ClientMessage::Flush {
            wid,
            width,
            height,
            stride: 0,
            frame: 1,
        }
    }

    fn status_item(wid: u32, registered: bool) -> ClientMessage {
        ClientMessage::StatusItem { wid, registered }
    }

    fn send(client: &mut UnixStream, pid: u32, message: ClientMessage) {
        client
            .write_all(&message.encode(pid, 0).to_bytes())
            .unwrap();
    }

    fn read_message(client: &mut UnixStream) -> (u32, ServerMessage) {
        let mut frame = [0; FRAME_LEN];
        client.read_exact(&mut frame).unwrap();
        let frame = AquaIpcMsg::from_bytes(&frame);
        (frame.pid, ServerMessage::decode(&frame).unwrap())
    }

    /// Send a request and return its reply, skipping events.
    fn exchange(
        server: &mut IpcServer,
        client: &mut UnixStream,
        pid: u32,
        message: ClientMessage,
    ) -> Reply {
        let seq = 42;
        client
            .write_all(&message.encode(pid, seq).to_bytes())
            .unwrap();
        server.poll();
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(1)))
            .unwrap();
        loop {
            let (to, reply) = read_message(client);
            if let ServerMessage::Reply(reply) | ServerMessage::FrameReply(reply) = reply {
                assert_eq!((reply.seq(), to), (seq, pid));
                return reply;
            }
        }
    }

    fn connect(server: &mut IpcServer, client: &mut UnixStream, pid: u32) -> Connected {
        exchange(server, client, pid, ClientMessage::Connect)
            .body()
            .expect("connected")
    }

    fn geometry(
        server: &mut IpcServer,
        client: &mut UnixStream,
        pid: u32,
        message: ClientMessage,
    ) -> Option<Geometry> {
        exchange(server, client, pid, message).body()
    }

    fn exchange_space<T: a4d_base::spaces::ReplyValue>(
        server: &mut IpcServer,
        client: &mut UnixStream,
        pid: u32,
        request: a4d_base::spaces::Request,
    ) -> Result<T, SpaceError> {
        let payload = a4d_base::spaces::encode(&request).unwrap();
        let header = ClientMessage::Spaces {
            len: payload.len() as u32,
        };
        client
            .write_all(&header.encode(pid, 43).to_bytes())
            .unwrap();
        // Exercise a header and partial payload arriving before the rest.
        let split = payload.len() / 2;
        client.write_all(&payload[..split]).unwrap();
        server.poll();
        client.write_all(&payload[split..]).unwrap();
        server.poll();

        let (to, reply) = read_message(client);
        let ServerMessage::SpacesReply { seq, status, len } = reply else {
            panic!("expected a Spaces reply, got {reply:?}");
        };
        assert_eq!((seq, to), (43, pid));
        let mut payload = vec![0; len as usize];
        client.read_exact(&mut payload).unwrap();
        if status != 0 {
            return Err(SpaceError::from_status(status));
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
            connect(&mut server, &mut a, 10).connection,
            connect(&mut server, &mut b, 20).connection,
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

        let mut server = temp_server();
        let mut a = UnixStream::connect(&server.socket_path).unwrap();
        let mut b = UnixStream::connect(&server.socket_path).unwrap();
        connect(&mut server, &mut a, 10);
        connect(&mut server, &mut b, 20);
        let mut pointer = |server: &mut IpcServer, client: &mut UnixStream, pid| -> PointerState {
            exchange(server, client, pid, ClientMessage::PointerState)
                .body()
                .expect("pointer state")
        };
        let mut input = InputRouter::new(false);
        input.set_pointer(&mut server, (640, 400));
        input.motion_to(&mut server, (150, 200));
        let first = pointer(&mut server, &mut a, 10);
        let time = first.input.timestamp_ns;
        assert_eq!((first.x, first.y), (150, 200));
        assert_ne!(time, 0);
        input.pointer_button(&mut server, 0x111, true, time + 1);
        input.pointer_button(&mut server, 0x112, true, time + 2);
        input.pointer_button(&mut server, 0x111, false, time + 3);
        for (client, pid) in [(&mut a, 10), (&mut b, 20)] {
            let reply = pointer(&mut server, client, pid);
            assert_eq!((reply.x, reply.y), (150, 200));
            assert_eq!(reply.input.timestamp_ns, time + 3);
            assert!(reply.input.is_pressed(2));
            assert!(!reply.input.is_pressed(1));
        }
        input.release_all(&mut server);
        assert_eq!(pointer(&mut server, &mut b, 20).input.buttons, 0);
    }

    #[test]
    fn app_sockets_query_each_others_windows_and_owners() {
        let mut server = temp_server();
        let mut a = UnixStream::connect(&server.socket_path).unwrap();
        let mut b = UnixStream::connect(&server.socket_path).unwrap();
        let a_id = connect(&mut server, &mut a, 10).connection;
        let b_id = connect(&mut server, &mut b, 20).connection;
        assert_ne!(a_id, b_id);
        let a_win = geometry(&mut server, &mut a, 10, create(0, 50, 40))
            .unwrap()
            .wid;
        let b_win = geometry(&mut server, &mut b, 20, create(0, 50, 40))
            .unwrap()
            .wid;
        assert_ne!(a_win, b_win);

        let bounds = |wid| ClientMessage::WindowBounds { wid };
        for (pid, wid, x) in [(10, a_win, 100), (20, b_win, 200)] {
            let client = if pid == 10 { &mut a } else { &mut b };
            let movement = ClientMessage::Move { wid, x, y: 0 };
            let moved = geometry(&mut server, client, pid, movement).unwrap();
            assert_eq!((moved.rect.x, moved.rect.width), (x, 50));
            // Simulate a frame carrying the window's old origin.
            send(client, pid, flush(wid, 50, 40));
            let rect = geometry(&mut server, client, pid, bounds(wid))
                .unwrap()
                .rect;
            assert_eq!((rect.x, rect.width, rect.height), (x, 50, 40));
            // The renderer sets this after importing a texture.
            server.windows.get_mut(&(pid, wid)).unwrap().presented = true;
        }

        for (client, pid, wid, owner, x) in [
            (&mut a, 10, b_win, b_id, 200),
            (&mut b, 20, a_win, a_id, 100),
        ] {
            let found = geometry(&mut server, client, pid, bounds(wid)).unwrap();
            assert_eq!((found.wid, found.rect.x, found.rect.width), (wid, x, 50));
            let at = ClientMessage::WindowAt { x: x + 10, y: 10 };
            let hit: Hit = exchange(&mut server, client, pid, at).body().unwrap();
            assert_eq!((hit.wid, hit.owner, hit.x), (wid, owner, x));
        }

        send(&mut a, 10, ClientMessage::Release { wid: a_win });
        assert_eq!(geometry(&mut server, &mut a, 10, bounds(a_win)), None);
        drop(b);
        assert_eq!(geometry(&mut server, &mut a, 10, bounds(b_win)), None);
        let at = ClientMessage::WindowAt { x: 210, y: 0 };
        let empty: Hit = exchange(&mut server, &mut a, 10, at).body().unwrap();
        assert_eq!(empty, Hit::default());
    }

    #[test]
    fn server_owns_window_metadata_and_placement() {
        let mut server = temp_server();
        let mut owner = UnixStream::connect(&server.socket_path).unwrap();
        let mut observer = UnixStream::connect(&server.socket_path).unwrap();
        let owner_id = connect(&mut server, &mut owner, 10).connection;
        connect(&mut server, &mut observer, 20);
        let request = ClientMessage::Create {
            wid: 0,
            rect: rect(-1, 800, 50, 40),
            backing_type: 3,
        };
        let created = geometry(&mut server, &mut owner, 10, request).unwrap();
        let wid = created.wid;
        assert_eq!((created.rect.x, created.rect.y), (120, 120));
        let request = ClientMessage::Shape {
            wid,
            rect: rect(700, 600, 60, 30),
            keep_origin: true,
        };
        let shape = geometry(&mut server, &mut owner, 10, request).unwrap();
        assert_eq!(shape.rect, rect(120, 120, 60, 30));

        let mut set = [0; 16];
        set[0] = 0b110;
        set[15] = 0xff;
        let mut clear = [0; 16];
        clear[0] = 0b010;
        let tags = |mask, clear| ClientMessage::WindowTags { wid, mask, clear };
        for request in [
            ClientMessage::Level { wid, level: 10 },
            ClientMessage::Order {
                wid,
                place: 1,
                relative_to: 0,
            },
            ClientMessage::WindowOpacity { wid, opaque: false },
            ClientMessage::WindowResolution {
                wid,
                resolution: 1.5,
            },
            tags(set, false),
            tags(clear, true),
        ] {
            send(&mut owner, 10, request);
        }
        server.poll();

        // The other connection can inspect the window, but cannot mutate it.
        let opaque = ClientMessage::WindowOpacity { wid, opaque: true };
        send(&mut observer, 20, opaque);
        let movement = ClientMessage::Move { wid, x: 0, y: 0 };
        let denied = geometry(&mut server, &mut observer, 20, movement.clone());
        assert_eq!(denied, None);
        let query = ClientMessage::WindowMetadata { wid };
        let meta: Metadata = exchange(&mut server, &mut observer, 20, query.clone())
            .body()
            .unwrap();
        let mut expected_tags = [0; 16];
        expected_tags[0] = 4;
        expected_tags[15] = 255;
        assert_eq!(
            meta,
            Metadata {
                wid,
                level: 10,
                backing_type: 3,
                ordered: true,
                opaque: false,
                owner: owner_id,
                tags: expected_tags,
                resolution: 1.5,
            }
        );

        send(&mut owner, 10, status_item(wid, true));
        let moved = geometry(&mut server, &mut owner, 10, movement).unwrap();
        assert_eq!((moved.rect.x, moved.rect.y), (1220, 0));
        let status: Metadata = exchange(&mut server, &mut observer, 20, query)
            .body()
            .unwrap();
        assert_eq!((status.level, status.ordered), (STATUS_LEVEL, true));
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
            server.handle_msg(pid, 0, status_item(1, true));
        }
        server.handle_msg(10, 0, status_item(1, true));
        assert_eq!(server.windows[&(10, 1)].x, 1242);
        assert_eq!(server.windows[&(20, 1)].x, 1204);
        let shape = ClientMessage::Shape {
            wid: 1,
            rect: rect(0, 0, 48, 24),
            keep_origin: false,
        };
        server.handle_msg(10, 0, shape);
        assert!(!server.handle_msg(10, 0, flush(1, 38, 24)));
        assert_eq!(server.windows[&(10, 1)].x, 1232);
        assert_eq!(server.windows[&(20, 1)].x, 1194);
        server.handle_msg(10, 0, ClientMessage::Release { wid: 1 });
        assert_eq!(server.windows[&(20, 1)].x, 1242);
        server.handle_msg(20, 0, status_item(1, false));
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
        let app_connect = connect(&mut server, &mut app, 10);
        let dock_connect = connect(&mut server, &mut dock, 20);
        assert_ne!(app_connect.connection, dock_connect.connection);
        let display = DisplayConfig {
            width: 1440,
            height: 900,
            refresh_hz: 60,
        };
        assert_eq!(app_connect.display, display);
        assert_eq!(dock_connect.display, display);

        let query = |server: &mut IpcServer, client: &mut UnixStream, pid| {
            let dock: DockBounds = exchange(server, client, pid, ClientMessage::DockBounds)
                .body()
                .expect("dock bounds");
            assert_eq!((dock.orientation, dock.reason), (2, 0));
            (dock.rect.x, dock.rect.y, dock.rect.width, dock.rect.height)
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

        let changed = server.handle_msg(30, 0, ClientMessage::ActivatePid { target: 10 });
        assert!(changed);
        assert_eq!(server.active_pid, Some(10));
        assert_eq!(server.front_window(), Some((10, 100)));
        assert_eq!(server.front_window_for(20), Some((20, 100)));
    }

    #[test]
    fn ui_element_pid_is_not_activated_by_its_first_flush() {
        let mut server = temp_server();
        server.active_pid = Some(20);
        let policy = ClientMessage::AppPolicy(AppPolicy::UiElement);
        assert!(!server.handle_msg(30, 0, policy));
        for (pid, wid) in [(30, 100), (40, 100)] {
            server.handle_msg(pid, 0, create(wid, 38, 24));
            server.handle_msg(pid, 0, flush(wid, 38, 24));
            if pid == 30 {
                assert_eq!(server.active_pid, Some(20));
            }
        }
        // A regular pid still activates on its first flush.
        assert_eq!(server.active_pid, Some(40));
    }
}
