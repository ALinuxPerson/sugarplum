use memmap2::Mmap;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use sugarplum_models::display::BYTES_PER_PIXEL;
use sugarplum_models::paths;
use sugarplum_models::{
    BackingType, ConnectionId, DesktopPoint, DesktopRect, DisplayConfig, DockOrientation,
    DockReason, OrderPlace, Pid, ScreenshotError, ScreenshotFlags, Seq, WindowId, WindowLevel,
    WindowTags,
};
use sugarplum_protocol::spaces::Error as SpaceError;
use sugarplum_protocol::{
    AppPolicy, ClientMessage, Connected, DockBounds, Encode, FRAME_LEN, FrameDecoder, Geometry,
    Hit, InputAction, InputEvent, MAGIC, Metadata, PointerState, Reply, ServerMessage,
};

const WINDOW_LIMIT: usize = 64;

pub struct AquaWindow {
    pub pid: Pid,
    pub wid: WindowId,
    owner: ConnectionId,
    pub rect: DesktopRect,
    pub stride: u32,
    pub level: WindowLevel,
    pub mapped: bool,
    ordered: Option<bool>,
    backing_type: BackingType,
    opaque: bool,
    resolution: f64,
    tags: WindowTags,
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
            rect: self.rect,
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

    fn new(pid: Pid, wid: WindowId) -> Self {
        Self {
            pid,
            wid,
            owner: ConnectionId::default(),
            rect: DesktopRect::default(),
            stride: 0,
            level: WindowLevel::default(),
            mapped: false,
            ordered: None,
            backing_type: BackingType::BUFFERED,
            opaque: true,
            resolution: 1.0,
            tags: WindowTags::default(),
            title: String::new(),
            dirty: false,
            shm_path: paths::backing(pid, wid).into_path_buf(),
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
        self.level == WindowLevel::DOCK
    }

    pub fn is_focusable(&self) -> bool {
        !self.is_menubar() && !self.is_dock() && self.level != WindowLevel::STATUS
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
        let (x, y) = (i64::from(self.rect.origin.x), i64::from(self.rect.origin.y));
        let left = x.max(0);
        let top = y.max(0);
        let right = (x + i64::from(self.rect.size.width)).min(desktop_width.into());
        let bottom = (y + i64::from(self.rect.size.height)).min(desktop_height.into());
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

pub type WindowKey = (Pid, WindowId);

/// A parsed screenshot request waiting for the renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenshotRequest {
    pub pid: Pid,
    pub seq: Seq,
    pub name: String,
    pub flags: ScreenshotFlags,
}

impl ScreenshotRequest {
    pub fn wants_cursor(&self) -> bool {
        self.flags.contains(ScreenshotFlags::CURSOR)
    }

    pub fn wants_output(&self) -> bool {
        self.flags.contains(ScreenshotFlags::OUTPUT)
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
    id: ConnectionId,
    registered: bool,
    pid: Option<Pid>,
    decoder: FrameDecoder,
    outgoing: VecDeque<Outgoing>,
    written: usize,
}

impl IpcClient {
    fn push(&mut self, pid: Pid, message: &ServerMessage) {
        self.push_payload(pid, message, Vec::new());
    }

    fn push_payload(&mut self, pid: Pid, message: &ServerMessage, payload: Vec<u8>) {
        if self.outgoing.len() >= 256 {
            let _ = self.stream.shutdown(std::net::Shutdown::Both);
            return;
        }
        self.outgoing.push_back(Outgoing {
            frame: message.encode(pid.into()).into(),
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
    next_connection: ConnectionId,
    next_window: WindowId,
    pub windows: BTreeMap<WindowKey, AquaWindow>,
    order: Vec<WindowKey>,
    desktop_width: u32,
    desktop_height: u32,
    status: Vec<WindowKey>,
    pub active_pid: Option<Pid>,
    seen_pids: HashSet<Pid>,
    ui_element_pids: HashSet<Pid>,
    layout_sent: HashSet<Pid>,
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
            next_connection: ConnectionId(0x10001),
            next_window: WindowId(100),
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
                        let Some(next) = self.next_connection.0.checked_add(1) else {
                            continue;
                        };
                        tracing::info!("client connected (total={})", self.clients.len() + 1);
                        self.clients.push(IpcClient {
                            stream,
                            id: self.next_connection,
                            registered: false,
                            pid: None,
                            decoder: FrameDecoder::default(),
                            outgoing: VecDeque::new(),
                            written: 0,
                        });
                        self.next_connection = ConnectionId(next);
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
                        client.decoder.push(&tmp[..n]);
                        loop {
                            let packet = match client.decoder.next_packet::<ClientMessage>() {
                                Ok(Some(packet)) => packet,
                                Ok(None) => break,
                                Err(error) => {
                                    tracing::warn!(%error, "closing client");
                                    disconnected = true;
                                    break;
                                }
                            };
                            let header = packet.frame.header();
                            if packet.frame.magic.get() != MAGIC || header.pid == Pid::default() {
                                continue;
                            }
                            let pid = client.pid.get_or_insert(header.pid);
                            if *pid == header.pid
                                && let Ok(message) = packet.message
                            {
                                msgs.push((client.id, header, message, packet.payload));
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
        pid: Pid,
        seq: Seq,
        mut message: ClientMessage,
        payload: &[u8],
    ) -> bool {
        use ClientMessage as C;
        let client = &self.clients[index];
        let id = client.id;
        let registered = client.registered;
        // Replies need a sequence number, and most requests a registered socket.
        let request = registered && seq != Seq::default();
        let owned = self
            .windows
            .get(&(pid, message.wid()))
            .is_some_and(|win| win.owner == id);
        let mut changed = false;
        let reply = match message {
            C::Spaces { .. } if seq != Seq::default() => {
                let result = if registered {
                    crate::space::dispatch(&mut self.spaces, payload)
                } else {
                    Err(SpaceError::Transport)
                };
                let (status, payload) = match result {
                    Ok(payload) => (Ok(()), payload),
                    Err(error) => (Err(error), Vec::new()),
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
            C::Connect if seq != Seq::default() => {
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
            C::Create {
                wid: WindowId::NONE,
                ..
            } if request => {
                let full =
                    self.windows.values().filter(|win| win.owner == id).count() >= WINDOW_LIMIT;
                match self.next_window.0.checked_add(1).filter(|_| !full) {
                    Some(next) => {
                        let assigned = self.next_window;
                        self.next_window = WindowId(next);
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
            C::WindowAt { point } if request => {
                let hit = self.window_at(point.x, point.y).map(|key| {
                    let win = &self.windows[&key];
                    Hit {
                        wid: win.wid,
                        owner: win.owner,
                        origin: win.rect.origin,
                    }
                });
                ServerMessage::Reply(Reply::new(seq, &hit.unwrap_or_default()))
            }
            C::PointerState if request => {
                let state = PointerState {
                    position: self.pointer.position,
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

    fn send_keyboard_layout(&mut self, pid: Pid) {
        tracing::info!(pid = pid.0, layout = %self.keyboard_layout, "sending keyboard layout");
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
            DesktopRect::new(
                left as i32,
                top as i32,
                (right - left) as u32,
                (bottom - top) as u32,
            )
        } else {
            DesktopRect::new(0, self.desktop_height as i32, self.desktop_width, 0)
        };
        // Big Sur's bottom Dock orientation, with no special reason.
        DockBounds {
            rect,
            orientation: DockOrientation::BOTTOM,
            reason: DockReason::NONE,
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
            right = right.saturating_sub(win.rect.size.width);
            let slot = DesktopPoint::new(right as i32, 0);
            if win.rect.origin == slot && notify != Some(key) {
                continue;
            }
            win.rect.origin = slot;
            let frame = win.geometry();
            tracing::info!(
                pid = pid.0,
                wid = wid.0,
                x = frame.rect.origin.x,
                width = frame.rect.size.width,
                "status frame"
            );
            self.queue(pid, &ServerMessage::StatusFrame(frame));
        }
    }

    fn handle_msg(&mut self, pid: Pid, seq: Seq, mut message: ClientMessage) -> bool {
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
                C::Create { rect, .. } if status => rect.origin = win.rect.origin,
                C::Shape {
                    rect, keep_origin, ..
                } if status || *keep_origin => rect.origin = win.rect.origin,
                C::Move { origin, .. } if status => *origin = win.rect.origin,
                _ => {}
            }
        }
        let resized = status
            && match message {
                C::Create { rect, .. } | C::Shape { rect, .. } => self
                    .windows
                    .get(&key)
                    .is_some_and(|w| w.rect.size != rect.size),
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
                    win.level = WindowLevel::STATUS;
                }
                self.layout_status(register.then_some(key));
                let place = if register {
                    OrderPlace::Above
                } else {
                    OrderPlace::Out
                };
                self.order_window(key, place, WindowId::NONE);
                true
            }
            C::AppPolicy(policy) => {
                let ui_element = policy == AppPolicy::UiElement;
                tracing::info!(pid = pid.0, ui_element, "app policy");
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
                win.rect = DesktopRect {
                    origin: DesktopPoint::new(
                        place(rect.origin.x, self.desktop_width),
                        place(rect.origin.y, self.desktop_height),
                    ),
                    size: rect.size,
                };
                win.backing_type = if backing_type == BackingType::RETAINED {
                    BackingType::BUFFERED
                } else {
                    backing_type
                };
                tracing::info!(
                    pid = pid.0,
                    wid = wid.0,
                    pos = %format_args!("({},{})", win.rect.origin.x, win.rect.origin.y),
                    size = %format_args!("{}x{}", rect.size.width, rect.size.height),
                    "window created"
                );
                true
            }
            C::Shape { rect, .. } => {
                let win = self
                    .windows
                    .entry(key)
                    .or_insert_with(|| AquaWindow::new(pid, wid));
                if win.rect.size != rect.size {
                    win.mmap = None;
                }
                win.rect = rect;
                tracing::info!(
                    pid = pid.0,
                    wid = wid.0,
                    pos = %format_args!("({},{})", rect.origin.x, rect.origin.y),
                    size = %format_args!("{}x{}", rect.size.width, rect.size.height),
                    "window shaped"
                );
                true
            }
            C::Move { origin, .. } => {
                let win = self
                    .windows
                    .entry(key)
                    .or_insert_with(|| AquaWindow::new(pid, wid));
                win.rect.origin = origin;
                tracing::info!(
                    pid = pid.0,
                    wid = wid.0,
                    pos = %format_args!("({},{})", origin.x, origin.y),
                    "window moved"
                );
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
                    win.level = WindowLevel::STATUS;
                }
                tracing::info!(pid = pid.0, wid = wid.0, title = ?win.title, "window titled");
                true
            }
            C::Flush {
                size,
                stride,
                frame,
                ..
            } => {
                let Some(win) = self.windows.get_mut(&key) else {
                    return false;
                };
                // Geometry comes from create, move and shape requests. A
                // frame produced before a resize cannot resize the window back.
                if win.rect.size != size {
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
                    size.width * BYTES_PER_PIXEL
                };
                win.dirty = true;
                if !win.rect.size.is_empty() && win.ordered != Some(false) {
                    win.mapped = true;
                }
                tracing::info!(
                    pid = pid.0,
                    wid = wid.0,
                    pos = %format_args!("({},{})", win.rect.origin.x, win.rect.origin.y),
                    size = %format_args!("{}x{}", win.rect.size.width, win.rect.size.height),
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
                tracing::info!(pid = pid.0, wid = wid.0, "window released");
                // AppKit can close its last document without disconnecting.
                // Activate the same window owner that will receive the next key.
                if front && let Some((next, _)) = self.front_window() {
                    self.activate(next);
                }
                true
            }
            C::Level { level, .. } => {
                if let Some(win) = self.windows.get_mut(&key) {
                    win.level = if status { WindowLevel::STATUS } else { level };
                    tracing::info!(
                        pid = pid.0,
                        wid = wid.0,
                        level = win.level.0,
                        "window level set"
                    );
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
                    if clear {
                        win.tags.remove(mask);
                    } else {
                        win.tags.insert(mask);
                    }
                }
                false
            }
            C::ActivatePid { target } => {
                if target == Pid::default() {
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
                    requester = pid.0,
                    target = target.0,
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
            C::Screenshot { name, flags } => {
                if crate::screenshot::valid_name(&name) {
                    self.screenshots.push_back(ScreenshotRequest {
                        pid,
                        seq,
                        name,
                        flags,
                    });
                } else {
                    tracing::warn!("screenshot failed name={name:?} error=invalid name");
                    self.reply_screenshot(pid, seq, Err(ScreenshotError::Name), (0, 0));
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

    fn order_window(&mut self, key: WindowKey, place: OrderPlace, relative_to: WindowId) {
        let Some(win) = self.windows.get_mut(&key) else {
            return;
        };
        win.mapped = place != OrderPlace::Out;
        win.ordered = Some(win.mapped);
        let activates = win.mapped && win.is_focusable();
        self.order.retain(|&item| item != key);
        let relative = self.order.iter().position(|&(_, wid)| wid == relative_to);
        let index = match (place, relative) {
            (OrderPlace::Front, _) => self.order.len(),
            (OrderPlace::Above, Some(index)) => index + 1,
            (_, Some(index)) => index,
            (OrderPlace::Below, None) => 0,
            _ => self.order.len(),
        };
        self.order.insert(index, key);
        let (pid, wid) = key;
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            place = i32::from(place),
            "window ordered"
        );
        self.note_launch(pid, activates);
    }

    fn note_launch(&mut self, pid: Pid, mapped: bool) {
        if mapped && self.seen_pids.insert(pid) && !self.ui_element_pids.contains(&pid) {
            self.activate(pid);
        }
    }

    pub fn activate(&mut self, pid: Pid) -> bool {
        if self.active_pid == Some(pid) {
            return false;
        }
        let previous = self.active_pid.replace(pid);
        tracing::info!(pid = pid.0, ?previous, "app activated");
        if let Some(previous) = previous {
            self.send_app(previous, false);
        }
        self.send_app(pid, true);
        true
    }

    fn send_app(&mut self, pid: Pid, active: bool) {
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
            .filter(|win| !win.is_menubar() && win.level < WindowLevel::DOCK)
            .chain(
                windows
                    .clone()
                    .filter(visible)
                    .filter(|win| !win.is_menubar() && win.level == WindowLevel::DOCK),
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
                    .filter(|win| !win.is_menubar() && win.level > WindowLevel::DOCK),
            )
    }

    pub fn front_window(&self) -> Option<WindowKey> {
        self.visible_windows()
            .rev()
            .find(|win| win.is_focusable())
            .map(|win| (win.pid, win.wid))
    }

    pub fn front_window_for(&self, pid: Pid) -> Option<WindowKey> {
        self.visible_windows()
            .rev()
            .find(|win| win.pid == pid && win.is_focusable())
            .map(|win| (win.pid, win.wid))
    }

    pub fn window_at(&self, x: i32, y: i32) -> Option<WindowKey> {
        self.visible_windows()
            .rev()
            .find(|win| {
                let dx = i64::from(x) - i64::from(win.rect.origin.x);
                let dy = i64::from(y) - i64::from(win.rect.origin.y);
                (0..i64::from(win.rect.size.width)).contains(&dx)
                    && (0..i64::from(win.rect.size.height)).contains(&dy)
                    && win.pixel_opaque(dx, dy)
            })
            .map(|win| (win.pid, win.wid))
    }

    /// Take the screenshot requests received so far.
    pub fn take_screenshots(&mut self) -> Vec<ScreenshotRequest> {
        self.screenshots.drain(..).collect()
    }

    /// Reply to a screenshot request.
    pub fn reply_screenshot(
        &mut self,
        pid: Pid,
        seq: Seq,
        result: Result<(), ScreenshotError>,
        size: (u32, u32),
    ) {
        let reply = ServerMessage::Screenshot {
            seq,
            result,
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

    fn queue(&mut self, pid: Pid, message: &ServerMessage) {
        let Some(client) = self.clients.iter_mut().find(|c| c.pid == Some(pid)) else {
            return;
        };
        Self::queue_for(client, pid, message);
    }

    fn queue_for(client: &mut IpcClient, pid: Pid, message: &ServerMessage) {
        if is_motion(message)
            && client.outgoing.len() > usize::from(client.written != 0)
            && let Some(last) = client.outgoing.back_mut()
            && last.motion
        {
            last.frame = message.encode(pid.into()).into();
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
    use sugarplum_models::{
        DesktopSize, MouseButton, SpaceId, SpaceLevel, SpaceMask, SpaceOwner, SpaceType,
    };
    use sugarplum_protocol::{Decode, Frame, Header, spaces};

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

    fn rect(x: i32, y: i32, width: u32, height: u32) -> DesktopRect {
        DesktopRect::new(x, y, width, height)
    }

    fn create(wid: u32, width: u32, height: u32) -> ClientMessage {
        ClientMessage::Create {
            wid: WindowId(wid),
            rect: rect(0, 0, width, height),
            backing_type: BackingType::RETAINED,
        }
    }

    fn flush(wid: u32, width: u32, height: u32) -> ClientMessage {
        ClientMessage::Flush {
            wid: WindowId(wid),
            size: DesktopSize::new(width, height),
            stride: 0,
            frame: 1,
        }
    }

    fn status_item(wid: u32, registered: bool) -> ClientMessage {
        ClientMessage::StatusItem {
            wid: WindowId(wid),
            registered,
        }
    }

    fn move_to(wid: u32, x: i32, y: i32) -> ClientMessage {
        ClientMessage::Move {
            wid: WindowId(wid),
            origin: DesktopPoint::new(x, y),
        }
    }

    fn request_bytes(pid: u32, seq: u32, message: &ClientMessage) -> [u8; FRAME_LEN] {
        let header = Header {
            pid: Pid(pid),
            seq: Seq(seq),
        };
        message.encode(header).into()
    }

    fn send(client: &mut UnixStream, pid: u32, message: ClientMessage) {
        client.write_all(&request_bytes(pid, 0, &message)).unwrap();
    }

    fn read_message(client: &mut UnixStream) -> (u32, ServerMessage) {
        let mut frame = [0; FRAME_LEN];
        client.read_exact(&mut frame).unwrap();
        let frame = Frame::from(frame);
        (frame.pid.get(), ServerMessage::decode(&frame).unwrap())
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
            .write_all(&request_bytes(pid, seq, &message))
            .unwrap();
        server.poll();
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(1)))
            .unwrap();
        loop {
            let (to, reply) = read_message(client);
            if let ServerMessage::Reply(reply) | ServerMessage::FrameReply(reply) = reply {
                assert_eq!((reply.seq(), to), (Seq(seq), pid));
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

    fn exchange_space<T: spaces::ReplyValue>(
        server: &mut IpcServer,
        client: &mut UnixStream,
        pid: u32,
        request: spaces::Request,
    ) -> Result<T, SpaceError> {
        let payload = spaces::encode(&request).unwrap();
        let header = ClientMessage::Spaces {
            len: payload.len() as u32,
        };
        client.write_all(&request_bytes(pid, 43, &header)).unwrap();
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
        assert_eq!((seq, to), (Seq(43), pid));
        let mut payload = vec![0; len as usize];
        client.read_exact(&mut payload).unwrap();
        status?;
        spaces::decode(&payload)
    }

    #[test]
    fn app_sockets_share_spaces_and_see_updates_from_other_clients() {
        use spaces::{ManagedDisplay as Layout, Request::*};

        let mut server = temp_server();
        let mut a = UnixStream::connect(&server.socket_path).unwrap();
        let mut b = UnixStream::connect(&server.socket_path).unwrap();
        assert_ne!(
            connect(&mut server, &mut a, 10).connection,
            connect(&mut server, &mut b, 20).connection,
        );

        let space: SpaceId =
            exchange_space(&mut server, &mut a, 10, Create(SpaceType::System)).unwrap();
        let ids: Vec<SpaceId> =
            exchange_space(&mut server, &mut b, 20, List(SpaceMask(7))).unwrap();
        assert_eq!(ids, [SpaceId::USER, space]);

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
            exchange_space(
                &mut server,
                &mut a,
                10,
                SetLevel {
                    space,
                    level: SpaceLevel(-3)
                }
            ),
            Ok(())
        );
        assert_eq!(
            exchange_space(&mut server, &mut b, 20, Level(space)),
            Ok(SpaceLevel(-3))
        );
        assert_eq!(
            exchange_space(
                &mut server,
                &mut a,
                10,
                AddOwner {
                    space,
                    owner: SpaceOwner(42)
                }
            ),
            Ok(())
        );
        assert_eq!(
            exchange_space(&mut server, &mut b, 20, Owners(space)),
            Ok(vec![SpaceOwner(42)])
        );

        let fullscreen: SpaceId =
            exchange_space(&mut server, &mut b, 20, Create(SpaceType::Fullscreen)).unwrap();
        let layout: Layout = exchange_space(&mut server, &mut a, 10, ManagedDisplay).unwrap();
        assert_eq!(
            layout
                .spaces
                .iter()
                .map(|record| record.id)
                .collect::<Vec<_>>(),
            [SpaceId::USER, fullscreen]
        );
        assert_eq!(
            exchange_space(
                &mut server,
                &mut b,
                20,
                SetCurrent {
                    display: layout.identifier,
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
            exchange_space(&mut server, &mut b, 20, List(SpaceMask(7))),
            Ok(vec![SpaceId::USER, space, fullscreen])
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
        assert_eq!(
            exchange_space(&mut server, &mut b, 20, Current),
            Ok(SpaceId::USER)
        );
    }

    #[test]
    fn app_sockets_share_pointer_position_and_buttons_without_a_window() {
        use crate::input::InputRouter;

        let mut server = temp_server();
        let mut a = UnixStream::connect(&server.socket_path).unwrap();
        let mut b = UnixStream::connect(&server.socket_path).unwrap();
        connect(&mut server, &mut a, 10);
        connect(&mut server, &mut b, 20);
        let pointer = |server: &mut IpcServer, client: &mut UnixStream, pid| -> PointerState {
            exchange(server, client, pid, ClientMessage::PointerState)
                .body()
                .expect("pointer state")
        };
        let mut input = InputRouter::new(false);
        input.set_pointer(&mut server, (640, 400));
        input.motion_to(&mut server, (150, 200));
        let first = pointer(&mut server, &mut a, 10);
        let time = first.input.timestamp_ns;
        assert_eq!(first.position, DesktopPoint::new(150, 200));
        assert_ne!(time, 0);
        input.pointer_button(&mut server, MouseButton::Right.evdev(), true, time + 1);
        input.pointer_button(&mut server, MouseButton::Center.evdev(), true, time + 2);
        input.pointer_button(&mut server, MouseButton::Right.evdev(), false, time + 3);
        for (client, pid) in [(&mut a, 10), (&mut b, 20)] {
            let reply = pointer(&mut server, client, pid);
            assert_eq!(reply.position, DesktopPoint::new(150, 200));
            assert_eq!(reply.input.timestamp_ns, time + 3);
            assert!(reply.input.is_pressed(MouseButton::Center));
            assert!(!reply.input.is_pressed(MouseButton::Right));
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
            let movement = move_to(wid.0, x, 0);
            let moved = geometry(&mut server, client, pid, movement).unwrap();
            assert_eq!((moved.rect.origin.x, moved.rect.size.width), (x, 50));
            // Simulate a frame carrying the window's old origin.
            send(client, pid, flush(wid.0, 50, 40));
            let found = geometry(&mut server, client, pid, bounds(wid))
                .unwrap()
                .rect;
            assert_eq!(found, rect(x, 0, 50, 40));
            // The renderer sets this after importing a texture.
            server.windows.get_mut(&(Pid(pid), wid)).unwrap().presented = true;
        }

        for (client, pid, wid, owner, x) in [
            (&mut a, 10, b_win, b_id, 200),
            (&mut b, 20, a_win, a_id, 100),
        ] {
            let found = geometry(&mut server, client, pid, bounds(wid)).unwrap();
            assert_eq!(
                (found.wid, found.rect.origin.x, found.rect.size.width),
                (wid, x, 50)
            );
            let at = ClientMessage::WindowAt {
                point: DesktopPoint::new(x + 10, 10),
            };
            let hit: Hit = exchange(&mut server, client, pid, at).body().unwrap();
            assert_eq!((hit.wid, hit.owner, hit.origin.x), (wid, owner, x));
        }

        send(&mut a, 10, ClientMessage::Release { wid: a_win });
        assert_eq!(geometry(&mut server, &mut a, 10, bounds(a_win)), None);
        drop(b);
        assert_eq!(geometry(&mut server, &mut a, 10, bounds(b_win)), None);
        let at = ClientMessage::WindowAt {
            point: DesktopPoint::new(210, 0),
        };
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
            wid: WindowId::NONE,
            rect: rect(-1, 800, 50, 40),
            backing_type: BackingType(3),
        };
        let created = geometry(&mut server, &mut owner, 10, request).unwrap();
        let wid = created.wid;
        assert_eq!(created.rect.origin, DesktopPoint::new(120, 120));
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
        let tags = |mask, clear| ClientMessage::WindowTags {
            wid,
            mask: WindowTags(mask),
            clear,
        };
        for request in [
            ClientMessage::Level {
                wid,
                level: WindowLevel(10),
            },
            ClientMessage::Order {
                wid,
                place: OrderPlace::Above,
                relative_to: WindowId::NONE,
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
        let movement = move_to(wid.0, 0, 0);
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
                level: WindowLevel(10),
                backing_type: BackingType(3),
                ordered: true,
                opaque: false,
                owner: owner_id,
                tags: WindowTags(expected_tags),
                resolution: 1.5,
            }
        );

        send(&mut owner, 10, status_item(wid.0, true));
        let moved = geometry(&mut server, &mut owner, 10, movement).unwrap();
        assert_eq!(moved.rect.origin, DesktopPoint::new(1220, 0));
        let status: Metadata = exchange(&mut server, &mut observer, 20, query)
            .body()
            .unwrap();
        assert_eq!((status.level, status.ordered), (WindowLevel::STATUS, true));
    }

    fn key(pid: u32, wid: u32) -> WindowKey {
        (Pid(pid), WindowId(wid))
    }

    /// Handle a message as if it had passed the socket checks.
    fn handle(server: &mut IpcServer, pid: u32, message: ClientMessage) -> bool {
        server.handle_msg(Pid(pid), Seq::default(), message)
    }

    fn x_of(server: &IpcServer, pid: u32, wid: u32) -> i32 {
        server.windows[&key(pid, wid)].rect.origin.x
    }

    fn add_window(
        server: &mut IpcServer,
        pid: u32,
        wid: u32,
        title: &str,
        level: WindowLevel,
        bounds: (i32, i32, u32, u32),
    ) {
        let key = key(pid, wid);
        let mut win = AquaWindow::new(key.0, key.1);
        win.title = title.to_string();
        win.level = level;
        win.rect = rect(bounds.0, bounds.1, bounds.2, bounds.3);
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
            let level = WindowLevel::STATUS;
            add_window(&mut server, pid, 1, "item", level, (-500, 800, 38, 24));
            handle(&mut server, pid, status_item(1, true));
        }
        handle(&mut server, 10, status_item(1, true));
        assert_eq!(x_of(&server, 10, 1), 1242);
        assert_eq!(x_of(&server, 20, 1), 1204);
        let shape = ClientMessage::Shape {
            wid: WindowId(1),
            rect: rect(0, 0, 48, 24),
            keep_origin: false,
        };
        handle(&mut server, 10, shape);
        assert!(!handle(&mut server, 10, flush(1, 38, 24)));
        assert_eq!(x_of(&server, 10, 1), 1232);
        assert_eq!(x_of(&server, 20, 1), 1194);
        handle(&mut server, 10, ClientMessage::Release { wid: WindowId(1) });
        assert_eq!(x_of(&server, 20, 1), 1242);
        handle(&mut server, 20, status_item(1, false));
        assert!(server.status.is_empty());
    }

    #[test]
    fn visible_windows_use_four_tiers() {
        let mut server = temp_server();
        let (popup, menu, normal) = (WindowLevel(101), WindowLevel(24), WindowLevel(0));
        add_window(&mut server, 10, 100, "Popup", popup, (0, 0, 100, 100));
        add_window(&mut server, 10, 101, "Menubar", menu, (0, 0, 1280, 24));
        add_window(
            &mut server,
            20,
            100,
            "Dock",
            WindowLevel::DOCK,
            (0, 0, 1280, 800),
        );
        add_window(&mut server, 10, 102, "Normal", normal, (100, 100, 200, 200));
        server.active_pid = Some(Pid(10));

        let ordered: Vec<WindowKey> = server
            .visible_windows()
            .map(|win| (win.pid, win.wid))
            .collect();
        assert_eq!(
            ordered,
            vec![key(10, 102), key(20, 100), key(10, 101), key(10, 100)]
        );
        assert_eq!(server.front_window(), Some(key(10, 100)));
    }

    #[test]
    fn status_item_overlays_menu_without_taking_keyboard_focus() {
        let mut server = temp_server();
        let (menu, normal) = (WindowLevel(24), WindowLevel(0));
        add_window(&mut server, 10, 100, "Normal", normal, (100, 100, 200, 200));
        add_window(&mut server, 10, 101, "Menubar", menu, (0, 0, 1280, 24));
        add_window(
            &mut server,
            20,
            100,
            "Item",
            WindowLevel::STATUS,
            (1242, 0, 38, 24),
        );
        server.active_pid = Some(Pid(10));
        assert_eq!(server.visible_windows().last().unwrap().pid, Pid(20));
        assert_eq!(server.front_window(), Some(key(10, 100)));
    }

    #[test]
    fn dock_transparent_pixels_pass_through_to_window_below() {
        let mut server = temp_server();
        add_window(
            &mut server,
            10,
            100,
            "App",
            WindowLevel(0),
            (0, 0, 100, 100),
        );
        add_window(
            &mut server,
            20,
            101,
            "Dock",
            WindowLevel::DOCK,
            (0, 0, 100, 100),
        );

        let mut buf = memmap2::MmapMut::map_anon(100 * 100 * 4).expect("anon mmap");
        // Mark row 90, col 50 opaque in Dock shelf (alpha = 255).
        let opaque_offset = (90 * 100 + 50) * 4 + 3;
        buf[opaque_offset] = 255;
        server.windows.get_mut(&key(20, 101)).unwrap().mmap =
            Some(buf.make_read_only().expect("readonly mmap"));

        assert_eq!(server.window_at(50, 10), Some(key(10, 100)));
        assert_eq!(server.window_at(50, 90), Some(key(20, 101)));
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
            assert_eq!(
                (dock.orientation, dock.reason),
                (DockOrientation::BOTTOM, DockReason::NONE)
            );
            (
                dock.rect.origin.x,
                dock.rect.origin.y,
                dock.rect.size.width,
                dock.rect.size.height,
            )
        };
        assert_eq!(query(&mut server, &mut app, 10), (0, 900, 1440, 0));
        let dock_level = WindowLevel::DOCK;
        add_window(&mut server, 20, 101, "Dock", dock_level, (30, 896, 10, 6));
        let window = server.windows.get_mut(&key(20, 101)).unwrap();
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

        server.order_window(key(20, 101), OrderPlace::Out, WindowId::NONE);
        assert_eq!(query(&mut server, &mut app, 10), (0, 900, 1440, 0));
    }

    #[test]
    fn activate_pid_raises_target_windows_and_updates_active_pid() {
        let mut server = temp_server();
        let normal = WindowLevel(0);
        add_window(
            &mut server,
            10,
            100,
            "Calculator",
            normal,
            (100, 100, 200, 200),
        );
        add_window(&mut server, 20, 100, "Finder", normal, (100, 100, 400, 400));
        add_window(
            &mut server,
            30,
            101,
            "Dock",
            WindowLevel::DOCK,
            (0, 0, 1280, 800),
        );
        server.active_pid = Some(Pid(20));

        let changed = handle(
            &mut server,
            30,
            ClientMessage::ActivatePid { target: Pid(10) },
        );
        assert!(changed);
        assert_eq!(server.active_pid, Some(Pid(10)));
        assert_eq!(server.front_window(), Some(key(10, 100)));
        assert_eq!(server.front_window_for(Pid(20)), Some(key(20, 100)));
    }

    #[test]
    fn ui_element_pid_is_not_activated_by_its_first_flush() {
        let mut server = temp_server();
        server.active_pid = Some(Pid(20));
        let policy = ClientMessage::AppPolicy(AppPolicy::UiElement);
        assert!(!handle(&mut server, 30, policy));
        for (pid, wid) in [(30, 100), (40, 100)] {
            handle(&mut server, pid, create(wid, 38, 24));
            handle(&mut server, pid, flush(wid, 38, 24));
            if pid == 30 {
                assert_eq!(server.active_pid, Some(Pid(20)));
            }
        }
        // A regular pid still activates on its first flush.
        assert_eq!(server.active_pid, Some(Pid(40)));
    }
}
