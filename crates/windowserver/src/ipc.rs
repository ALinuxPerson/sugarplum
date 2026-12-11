use memmap2::Mmap;
use smithay::backend::renderer::gles::GlesTexture;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

pub const AQUA_MAGIC: u32 = 0x4151_5541;
pub const OP_CREATE: u32 = 1;
pub const OP_SHAPE: u32 = 2;
pub const OP_MOVE: u32 = 3;
pub const OP_ORDER: u32 = 4;
pub const OP_TITLE: u32 = 5;
pub const OP_FLUSH: u32 = 6;
pub const OP_RELEASE: u32 = 7;
pub const OP_POINTER_MOTION: u32 = 100;
pub const OP_POINTER_BUTTON: u32 = 101;
pub const OP_KEYBOARD_KEY: u32 = 102;
pub const OP_APP_ACTIVATE: u32 = 103;
pub const OP_KEYBOARD_LAYOUT: u32 = 104;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AquaIpcMsg {
    pub magic: u32,
    pub op: u32,
    pub wid: u32,
    pub pid: u32,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub arg0: i32,
    pub seq: u32,
    pub text: [u8; 24],
}

const _: () = assert!(std::mem::size_of::<AquaIpcMsg>() == 64);

impl AquaIpcMsg {
    pub fn from_bytes(buf: &[u8; 64]) -> Self {
        let mut text = [0u8; 24];
        text.copy_from_slice(&buf[40..64]);
        Self {
            magic: u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]),
            op: u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]),
            wid: u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]),
            pid: u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]),
            x: i32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]),
            y: i32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]),
            w: u32::from_le_bytes([buf[24], buf[25], buf[26], buf[27]]),
            h: u32::from_le_bytes([buf[28], buf[29], buf[30], buf[31]]),
            arg0: i32::from_le_bytes([buf[32], buf[33], buf[34], buf[35]]),
            seq: u32::from_le_bytes([buf[36], buf[37], buf[38], buf[39]]),
            text,
        }
    }

    pub fn to_bytes(&self) -> [u8; 64] {
        let mut out = [0u8; 64];
        out[0..4].copy_from_slice(&self.magic.to_le_bytes());
        out[4..8].copy_from_slice(&self.op.to_le_bytes());
        out[8..12].copy_from_slice(&self.wid.to_le_bytes());
        out[12..16].copy_from_slice(&self.pid.to_le_bytes());
        out[16..20].copy_from_slice(&self.x.to_le_bytes());
        out[20..24].copy_from_slice(&self.y.to_le_bytes());
        out[24..28].copy_from_slice(&self.w.to_le_bytes());
        out[28..32].copy_from_slice(&self.h.to_le_bytes());
        out[32..36].copy_from_slice(&self.arg0.to_le_bytes());
        out[36..40].copy_from_slice(&self.seq.to_le_bytes());
        out[40..64].copy_from_slice(&self.text);
        out
    }

    pub fn text_str(&self) -> String {
        let end = self
            .text
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.text.len());
        String::from_utf8_lossy(&self.text[..end]).into_owned()
    }
}

pub struct AquaWindow {
    pub pid: u32,
    pub wid: u32,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub stride: u32,
    pub mapped: bool,
    pub explicitly_hidden: bool,
    pub title: String,
    pub dirty: bool,
    pub shm_path: PathBuf,
    pub mmap: Option<Mmap>,
    pub texture: Option<GlesTexture>,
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
            mapped: false,
            explicitly_hidden: false,
            title: String::new(),
            dirty: false,
            shm_path: PathBuf::from(format!("/tmp/aqua-win-{}-{}.shm", pid, wid)),
            mmap: None,
            texture: None,
        }
    }
}

impl AquaWindow {
    pub fn is_menubar(&self) -> bool {
        self.title == "Menubar"
    }
}

pub type WindowKey = (u32, u32);

struct IpcClient {
    stream: UnixStream,
    pid: Option<u32>,
    buf: Vec<u8>,
    outgoing: VecDeque<[u8; 64]>,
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
    pub active_pid: Option<u32>,
    seen_pids: HashSet<u32>,
    layout_sent: HashSet<u32>,
    keyboard_layout: String,
}

impl IpcServer {
    pub fn bind(socket_path: &Path) -> io::Result<Self> {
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
            active_pid: None,
            seen_pids: HashSet::new(),
            layout_sent: HashSet::new(),
            keyboard_layout: "us".to_string(),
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
                        while self.clients[i].buf.len() >= 64 {
                            let mut frame = [0u8; 64];
                            frame.copy_from_slice(&self.clients[i].buf[..64]);
                            self.clients[i].buf.drain(..64);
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
                changed |= self.windows.len() != count;
                if self.active_pid == Some(pid) {
                    self.active_pid = None;
                    let next = self
                        .visible_windows()
                        .rev()
                        .find(|win| !win.is_menubar())
                        .map(|win| win.pid);
                    if let Some(next) = next {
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

    fn handle_msg(&mut self, msg: AquaIpcMsg) -> bool {
        if self.layout_sent.insert(msg.pid) {
            self.send_keyboard_layout(msg.pid);
        }
        let key = (msg.pid, msg.wid);
        if !self.windows.contains_key(&key) && (OP_CREATE..=OP_FLUSH).contains(&msg.op) {
            self.order.push(key);
        }
        match msg.op {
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
                let first = win.mapped && !win.is_menubar();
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
                        #[allow(unsafe_code, reason = "Reuse the shared pixels for texture uploads")]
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
                    msg.w * 4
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
                let first = win.mapped && !win.is_menubar();
                self.note_launch(msg.pid, first);
                true
            }
            OP_RELEASE => {
                self.windows.remove(&key);
                self.order.retain(|&item| item != key);
                tracing::info!("OP_RELEASE pid={} wid={}", msg.pid, msg.wid);
                true
            }
            other => {
                tracing::debug!("unhandled op={} pid={} wid={}", other, msg.pid, msg.wid);
                false
            }
        }
    }

    fn note_launch(&mut self, pid: u32, mapped: bool) {
        if mapped && self.seen_pids.insert(pid) {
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
            win.mapped && win.texture.is_some() && (!win.is_menubar() || Some(win.pid) == active)
        };
        windows
            .clone()
            .filter(visible)
            .filter(|win| !win.is_menubar())
            .chain(windows.filter(visible).filter(|win| win.is_menubar()))
    }

    pub fn window_at(&self, x: i32, y: i32) -> Option<WindowKey> {
        self.visible_windows()
            .rev()
            .find(|win| {
                let dx = i64::from(x) - i64::from(win.x);
                let dy = i64::from(y) - i64::from(win.y);
                (0..i64::from(win.w)).contains(&dx) && (0..i64::from(win.h)).contains(&dy)
            })
            .map(|win| (win.pid, win.wid))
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
