//! The WindowServer state machine: windows, stacking, Spaces, pointer, keyboard
//! and client sessions, with no I/O.
//!
//! The caller owns the sockets, the shared-memory mappings, the clock and the
//! screen. It passes in client messages and input, and carries out the
//! [`Effects`] that come back.

#![forbid(unsafe_code)]

mod background;
mod backing;
mod input;
mod pointer;
mod requests;
mod screenshot;
mod sessions;
mod spaces;
mod stacking;
mod window;

use sugarplum_models::{
    ConnectionId, DesktopOffset, DesktopPoint, DesktopSize, DisplayConfig, Pid, ScreenshotError,
    Seq,
};
use sugarplum_protocol::ServerMessage;

pub use backing::Backings;
pub use input::{Hotkey, Input, is_modifier};
pub use screenshot::ScreenshotRequest;
pub use window::{Window, WindowKey};

use background::Background;
use input::Keyboard;
use pointer::Pointer;
use sessions::Sessions;
use spaces::Spaces;
use stacking::Stacking;
use window::Windows;

/// How often a fade wants a new frame: about 34 ms, as Big Sur's WindowServer steps its fades.
pub const FADE_STEP: std::time::Duration = std::time::Duration::from_millis(34);

/// What stays fixed for a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// The logical desktop size.
    pub desktop: DesktopSize,
    /// Backing pixels per desktop point (1 or 2).
    pub scale: u32,
    /// The XKB layout announced to apps.
    pub keyboard_layout: String,
    /// Report Ctrl+Alt+F1..F12 and Ctrl+Alt+Backspace as [`Hotkey`]s instead of
    /// forwarding them.
    pub hotkeys: bool,
}

/// A message to put on a client's socket.
#[derive(Debug)]
pub struct Delivery {
    /// The receiving connection.
    pub to: ConnectionId,
    /// The process the message is addressed to.
    pub pid: Pid,
    /// The message.
    pub message: ServerMessage,
    /// The bytes that follow its frame, usually none.
    pub payload: Vec<u8>,
}

/// What the caller has to do after an event.
#[derive(Debug, Default)]
#[must_use = "the messages in the effects have not been sent yet"]
pub struct Effects {
    /// Messages to send, in order.
    pub deliveries: Vec<Delivery>,
    /// Screenshots to take, then answer with
    /// [`WindowServer::complete_screenshot`].
    pub screenshots: Vec<ScreenshotRequest>,
    /// What is on screen changed.
    pub redraw: bool,
    /// The pointer moved, which only matters to a caller that draws the cursor.
    pub moved: bool,
    /// A compositor shortcut was pressed.
    pub hotkey: Option<Hotkey>,
}

impl Effects {
    fn send(&mut self, to: ConnectionId, pid: Pid, message: ServerMessage) {
        self.deliveries.push(Delivery {
            to,
            pid,
            message,
            payload: Vec::new(),
        });
    }
}

/// The session's window state.
pub struct WindowServer<B> {
    config: Config,
    backings: B,
    windows: Windows,
    stacking: Stacking,
    spaces: Spaces,
    pointer: Pointer,
    keyboard: Keyboard,
    background: Background,
    sessions: Sessions,
}

impl<B: Backings> WindowServer<B> {
    /// An empty session.
    pub fn new(config: Config, backings: B) -> Self {
        let keyboard = Keyboard::new(config.hotkeys);
        Self {
            config,
            backings,
            windows: Windows::default(),
            stacking: Stacking::default(),
            spaces: Spaces::default(),
            pointer: Pointer::default(),
            keyboard,
            background: Background::default(),
            sessions: Sessions::default(),
        }
    }

    /// The logical desktop size.
    pub const fn desktop(&self) -> DesktopSize {
        self.config.desktop
    }

    /// The virtual display mode announced to connecting clients.
    pub const fn display(&self) -> DisplayConfig {
        DisplayConfig {
            width: self.config.desktop.width,
            height: self.config.desktop.height,
            refresh_hz: 60,
            scale: if self.config.scale == 0 {
                1
            } else {
                self.config.scale
            },
        }
    }

    /// The window pixels.
    pub const fn backings(&self) -> &B {
        &self.backings
    }

    /// Where the pointer is.
    pub const fn pointer_position(&self) -> DesktopPoint {
        self.pointer.position
    }

    /// The app that has the menu bar and keyboard.
    pub const fn active_pid(&self) -> Option<Pid> {
        self.sessions.active
    }

    /// The window with this key.
    pub fn window(&self, key: WindowKey) -> Option<&Window> {
        self.windows.get(key)
    }

    /// Windows whose latest frame has not been presented.
    pub fn dirty_windows(&self) -> impl Iterator<Item = &Window> {
        self.windows.iter().filter(|win| {
            win.dirty && !win.rect().size.is_empty() && !win.backing_size().is_empty()
        })
    }

    /// Record that a window's latest frame reached the renderer. A window is
    /// not visible before its first one.
    pub fn mark_presented(&mut self, key: WindowKey) {
        if let Some(win) = self.windows.get_mut(key) {
            win.presented = true;
            win.dirty = false;
        }
    }

    /// The windows on screen, bottom first.
    pub fn visible_windows(&self) -> impl DoubleEndedIterator<Item = &Window> {
        self.stacking.visible(&self.windows, self.sessions.active)
    }

    /// The windows to draw, bottom first: the visible ones and those fading out after an order-out.
    pub fn drawn_windows(&self) -> impl DoubleEndedIterator<Item = &Window> {
        self.stacking.drawn(&self.windows, self.sessions.active)
    }

    /// Whether a window is fading out, so the screen changes with time and wants a frame every
    /// [`FADE_STEP`] until it is over.
    pub fn fading(&self) -> bool {
        self.windows.iter().any(Window::is_fading)
    }

    /// Move the fades to `now_ns`, a monotonic time. The first call after a fade began is when it
    /// starts, so a frame is drawn at full opacity first. Returns whether anything changed.
    pub fn tick(&mut self, now_ns: u64) -> bool {
        let mut changed = false;
        for win in self.windows.iter_mut() {
            if win.is_fading() {
                changed = true;
                if win.advance_fade(now_ns) {
                    tracing::debug!(pid = win.pid().0, wid = win.wid().0, "fade ended");
                }
            }
        }
        changed
    }

    /// The topmost window that can take the keyboard.
    pub fn front_window(&self) -> Option<WindowKey> {
        self.visible_windows()
            .rev()
            .find(|win| win.is_focusable())
            .map(Window::key)
    }

    /// The topmost window of one app that can take the keyboard.
    pub fn front_window_for(&self, pid: Pid) -> Option<WindowKey> {
        self.visible_windows()
            .rev()
            .find(|win| win.pid() == pid && win.is_focusable())
            .map(Window::key)
    }

    /// The window that receives a click at this point.
    pub fn window_at(&self, point: DesktopPoint) -> Option<WindowKey> {
        self.visible_windows()
            .rev()
            .find(|win| {
                let rect = win.rect();
                let dx = i64::from(point.x) - i64::from(rect.origin.x);
                let dy = i64::from(point.y) - i64::from(rect.origin.y);
                (0..i64::from(rect.size.width)).contains(&dx)
                    && (0..i64::from(rect.size.height)).contains(&dy)
                    && win.pixel_opaque(self.backings.pixels(win.key()), DesktopOffset::new(dx, dy))
            })
            .map(Window::key)
    }

    /// Add a client socket. `None` once connection IDs run out.
    pub fn connect(&mut self) -> Option<ConnectionId> {
        self.sessions.connect()
    }

    /// Bind a client to the process named in its first frame. `false` for a
    /// frame that names no process or another one, which must be ignored.
    pub fn identify(&mut self, client: ConnectionId, pid: Pid) -> bool {
        self.sessions.identify(client, pid)
    }

    /// Remove a client and its windows.
    pub fn disconnect(&mut self, client: ConnectionId) -> Effects {
        let mut fx = Effects::default();
        let Some(pid) = self.sessions.disconnect(client) else {
            return fx;
        };
        self.background.remove_client(client);
        let released = self.windows.remove_owned_by(client);
        for &key in &released {
            self.spaces.forget_window(key.1);
            self.backings.unmap(key);
        }
        if !released.is_empty() {
            self.stacking.retain(&self.windows);
            self.layout_status(None, &mut fx);
            fx.redraw = true;
        }
        if !self.sessions.is_connected(pid) {
            self.sessions.forget(pid);
            if self.sessions.active == Some(pid) {
                self.sessions.active = None;
                if let Some((next, _)) = self.front_window() {
                    self.activate(next, &mut fx);
                }
                fx.redraw = true;
            }
        }
        fx
    }

    /// Answer a screenshot request.
    pub fn complete_screenshot(
        &mut self,
        pid: Pid,
        seq: Seq,
        result: Result<(), ScreenshotError>,
        size: (u32, u32),
    ) -> Effects {
        let mut fx = Effects::default();
        self.reply_screenshot(pid, seq, result, size, &mut fx);
        fx
    }

    fn reply_screenshot(
        &self,
        pid: Pid,
        seq: Seq,
        result: Result<(), ScreenshotError>,
        size: (u32, u32),
        fx: &mut Effects,
    ) {
        let reply = ServerMessage::Screenshot {
            seq,
            result,
            width: size.0,
            height: size.1,
        };
        self.notify(pid, reply, fx);
    }

    /// Send an app a message it did not ask for.
    fn notify(&self, pid: Pid, message: ServerMessage, fx: &mut Effects) {
        if let Some(to) = self.sessions.client_for(pid) {
            fx.send(to, pid, message);
        }
    }

    /// Give an app the menu bar and keyboard. `false` if it already had them.
    fn activate(&mut self, pid: Pid, fx: &mut Effects) -> bool {
        if self.sessions.active == Some(pid) {
            return false;
        }
        let previous = self.sessions.active.replace(pid);
        tracing::info!(pid = pid.0, ?previous, "app activated");
        if let Some(previous) = previous {
            self.notify(previous, ServerMessage::AppActivate { active: false }, fx);
        }
        self.notify(pid, ServerMessage::AppActivate { active: true }, fx);
        true
    }
}
