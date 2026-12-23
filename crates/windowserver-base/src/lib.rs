//! The WindowServer state machine: windows, stacking, Spaces, pointer, keyboard
//! and client sessions, with no I/O.
//!
//! The caller owns the sockets, the shared-memory mappings, the clock and the
//! screen. It passes in client messages and input, and carries out the
//! [`Effects`] that come back.

#![forbid(unsafe_code)]

/// Log a warning a peer can trigger: the first of each kind on a connection at `warn`, the repeats at `debug`.
macro_rules! peer_warn {
    ($server:expr, $client:expr, $kind:literal, $($rest:tt)+) => {
        if $server.sessions.first_warning($client, $kind) {
            tracing::warn!($($rest)+);
        } else {
            tracing::debug!($($rest)+);
        }
    };
}

mod background;
mod backing;
mod events;
mod groups;
mod input;
mod key_translation;
pub mod limits;
mod mach;
mod menu_bar;
mod operations;
mod pointer;
mod requests;
mod screenshot;
mod sessions;
mod spaces;
mod stacking;
pub mod uchr;
mod window;
mod window_list;

use sugarplum_models::{
    ConnectionId, DesktopPoint, DesktopSize, DisplayConfig, DisplayScale, HostTime, Pid,
    PortHandle, RefreshRate, ScreenshotError, Seq, WindowId,
};
use sugarplum_protocol::ServerMessage;

pub use backing::Backings;
pub use input::{Hotkey, Input, is_modifier};
pub use mach::{Application, MachConnection, StructuralRegion};
pub use menu_bar::MenuBarView;
pub use screenshot::ScreenshotRequest;
pub use window::{MachWindow, Window, WindowKey};
pub use window_list::WindowListRequest;

use background::Background;
use groups::OrderingGroups;
use input::Keyboard;
use key_translation::KeyTranslation;
use menu_bar::MenuBars;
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
    /// Backing pixels per desktop point.
    pub scale: DisplayScale,
    /// The XKB layout announced to apps.
    pub keyboard_layout: String,
    /// Report Ctrl+Alt+F1..F12 and Ctrl+Alt+Backspace as [`Hotkey`]s instead of
    /// forwarding them.
    pub hotkeys: bool,
    /// The user the compositor runs as, which the session dictionary names (`CopySessionClientDictionary`). Base does no
    /// I/O: the compositor looks it up.
    pub session_user: sugarplum_mig::connection::SessionUser,
}

/// What a client of Apple's SkyLight names when it connects, besides its process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MachClient {
    /// Its bundle identifier.
    pub bundle: String,
    /// The relay's handle for the port it wants event wakeups on.
    pub event_port: PortHandle,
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
    /// Window lists to write to files, then answer with [`WindowServer::complete_window_list`].
    pub window_lists: Vec<WindowListRequest>,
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
    groups: OrderingGroups,
    spaces: Spaces,
    pointer: Pointer,
    keyboard: Keyboard,
    /// What keys type in the Mach clients' events.
    key_translation: KeyTranslation,
    background: Background,
    sessions: Sessions,
    menu_bars: MenuBars,
    memory: mach::Memory,
    /// The color spaces clients registered, for the whole session.
    color_spaces: mach::ColorSpaces,
    /// The seed of the display system state Apple's SkyLight caches: it sends back the one it has, and gets the
    /// state only when it differs. Starts at 8 (what the Big Sur reference VM answered) and is bumped by nothing yet:
    /// the display configuration does not change after the session starts.
    display_seed: u64,
    /// The seed of the display configuration `DisplayChangedSeedCheckValidity` compares against: 4 as recorded.
    display_changed_seed: sugarplum_models::DisplayChangedSeed,
    /// The next number for a show or hide request queued for an application.
    next_service_request: u32,
    /// Connections that present buffers for their process's windows, and the process (`ClientMessage::Present`).
    presenters: rustc_hash::FxHashMap<ConnectionId, Pid>,
    /// The structural regions clients added, by id, and the next id to hand out.
    structural:
        std::collections::BTreeMap<sugarplum_models::StructuralRegionId, mach::StructuralRegion>,
    next_structural_id: sugarplum_models::StructuralRegionId,
    /// The latest time the caller gave the server: the timestamp of events that no input
    /// stamped, such as an app's activation.
    clock: HostTime,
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
            groups: OrderingGroups::default(),
            spaces: Spaces::default(),
            pointer: Pointer::default(),
            keyboard,
            key_translation: KeyTranslation::default(),
            background: Background::default(),
            sessions: Sessions::default(),
            menu_bars: MenuBars::default(),
            memory: mach::Memory::default(),
            color_spaces: mach::ColorSpaces::default(),
            display_seed: 8,
            display_changed_seed: sugarplum_models::DisplayChangedSeed(4),
            next_service_request: 1,
            presenters: rustc_hash::FxHashMap::default(),
            structural: std::collections::BTreeMap::new(),
            next_structural_id: sugarplum_models::StructuralRegionId(1),
            clock: HostTime::default(),
        }
    }

    /// The logical desktop size.
    pub const fn desktop(&self) -> DesktopSize {
        self.config.desktop
    }

    /// The virtual display mode announced to connecting clients.
    pub const fn display(&self) -> DisplayConfig {
        DisplayConfig {
            size: self.config.desktop,
            refresh: RefreshRate(60),
            scale: self.config.scale,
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

    /// The windows on screen, bottom first, not counting the menu bar the server draws itself.
    pub fn visible_windows(&self) -> impl DoubleEndedIterator<Item = &Window> {
        self.stacking
            .visible(&self.windows)
            .filter(|win| !self.is_bar_image(win))
    }

    /// The windows to draw, bottom first: the visible ones and those fading out after an order-out.
    /// The apps' menu bar image windows are not among them: the server draws the bar itself, from
    /// [`WindowServer::menu_bar`], between [`WindowServer::drawn_below_menu_bar`] and
    /// [`WindowServer::drawn_above_menu_bar`].
    pub fn drawn_windows(&self) -> impl DoubleEndedIterator<Item = &Window> {
        self.drawn_below_menu_bar()
            .chain(self.drawn_above_menu_bar())
    }

    /// The windows to draw under the menu bar, bottom first: everything up to and including the Dock.
    pub fn drawn_below_menu_bar(&self) -> impl DoubleEndedIterator<Item = &Window> {
        self.stacking
            .drawn_below_menu_bar(&self.windows)
            .filter(|win| !self.is_bar_image(win))
    }

    /// The windows to draw over the menu bar, bottom first: those above the Dock's level, such as
    /// status items and menus.
    pub fn drawn_above_menu_bar(&self) -> impl DoubleEndedIterator<Item = &Window> {
        self.stacking
            .drawn_above_menu_bar(&self.windows)
            .filter(|win| !self.is_bar_image(win))
    }

    /// Whether the window only holds menu bar pixels for the server to draw: one that its own
    /// connection named in `SLSSetMenuBars`. It is on no screen and takes no events.
    fn is_bar_image(&self, win: &Window) -> bool {
        self.menu_bars.names_image(win.owner, win.wid())
    }

    /// The menu bar to draw: the bar owner's record, or until it has one the previous record, as long
    /// as the window it names still exists.
    pub fn menu_bar(&self) -> MenuBarView {
        let desktop = self.config.desktop;
        let mut view = MenuBarView {
            rect: menu_bar::bar_rect(desktop.width, desktop.height),
            image: None,
            highlight: None,
            tint: None,
        };
        let Some((client, record)) = self.menu_bars.shown() else {
            return view;
        };
        let image = self
            .sessions
            .pid_of(client)
            .map(|pid| (pid, record.image_window));
        let image = image.filter(|&key| {
            record.image_window != WindowId::NONE
                && self.windows.get(key).is_some_and(|win| win.owner == client)
        });
        // A record that is only kept until the owner sends its own is dropped with its window.
        if image.is_none() && self.menu_bars.owner() != Some(client) {
            return view;
        }
        view.image = image;
        view.highlight = record.highlight;
        view.tint = record.tint;
        view
    }

    /// Whether a window is fading out, so the screen changes with time and wants a frame every
    /// [`FADE_STEP`] until it is over.
    pub fn fading(&self) -> bool {
        self.windows.iter().any(Window::is_fading)
    }

    /// Move the fades to `now`. The first call after a fade began is when it
    /// starts, so a frame is drawn at full opacity first. Returns whether anything changed.
    pub fn tick(&mut self, now: HostTime) -> bool {
        self.clock = self.clock.max(now);
        let mut changed = false;
        for win in self.windows.iter_mut() {
            if win.is_fading() {
                changed = true;
                if win.advance_fade(now) {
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

    /// The window that receives a click at this point. The menu bar is not a window here.
    pub fn window_at(&self, point: DesktopPoint) -> Option<WindowKey> {
        self.visible_windows()
            .rev()
            .find(|win| self.hits(win, point))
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

    /// The bundle identifier a Mach client named when it connected.
    pub fn bundle_of(&self, client: ConnectionId) -> Option<&str> {
        self.sessions.bundle_of(client)
    }

    /// The relay handle of the port a Mach client wants its event wakeups on.
    pub fn event_port_of(&self, client: ConnectionId) -> Option<PortHandle> {
        self.sessions.event_port_of(client)
    }

    /// What a Mach client has told the server and made it hold, or `None` for a connection that did not connect over Mach.
    pub fn mach_connection(&self, client: ConnectionId) -> Option<&MachConnection> {
        self.sessions.mach(client)
    }

    /// The structural regions clients added, in id order.
    pub fn structural_regions(
        &self,
    ) -> impl Iterator<Item = (sugarplum_models::StructuralRegionId, &StructuralRegion)> {
        self.structural.iter().map(|(&id, region)| (id, region))
    }

    /// Whether a connection is a presenter, which no app pid is bound to.
    pub fn is_presenter(&self, client: ConnectionId) -> bool {
        self.presenters.contains_key(&client)
    }

    /// Whether a client socket has named this process and not yet closed.
    pub fn is_connected(&self, pid: Pid) -> bool {
        self.sessions.is_connected(pid)
    }

    /// Register a client: bind it to the process it names, as every message does, and mark it as taking part
    /// in the session. `Connect` and the Mach handshake's `NewConnectionPort` both do exactly this and
    /// differ only in `mach`, what a Mach client names besides its process. `false` if the client names
    /// another process than before, in which case nothing changed.
    fn register_client(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        mach: Option<MachClient>,
    ) -> bool {
        if !self.identify(client, pid) {
            return false;
        }
        self.sessions.register(client);
        if let Some(MachClient { bundle, event_port }) = mach {
            self.sessions.set_mach(client, bundle, event_port);
        }
        true
    }

    /// Remove a client and its windows.
    pub fn disconnect(&mut self, client: ConnectionId) -> Effects {
        let mut fx = self.disconnect_client(client);
        self.route_mach(&mut fx);
        fx
    }

    fn disconnect_client(&mut self, client: ConnectionId) -> Effects {
        let mut fx = Effects::default();
        self.memory.forget(client);
        if let Some(presenting) = self.presenters.remove(&client) {
            self.client_backing_presenter_left(presenting);
        }
        self.structural.retain(|_, region| region.owner != client);
        let mach = self.sessions.is_mach(client);
        let Some(pid) = self.sessions.disconnect(client) else {
            return fx;
        };
        // The windows of a Mach connection are told to the process's presenter, which is still there at this point: it
        // goes with the process's last Mach connection, just below.
        let presenter = self.presenter_of(pid).filter(|_| mach);
        // The presenter of a process goes with its last Mach connection.
        if !self.sessions.has_mach_connection(pid) {
            self.presenters.retain(|_, presenting| *presenting != pid);
        }
        self.background.remove_client(client);
        let bar_changed = self.menu_bars.disconnect(client);
        if bar_changed {
            fx.redraw = true;
        }
        let released = self.windows.remove_owned_by(client);
        tracing::info!(
            cid = client.0,
            pid = pid.0,
            windows = released.len(),
            "window released at disconnect"
        );
        for &key in &released {
            self.spaces.forget_window(key.1);
            self.groups.detach_all(key);
            if mach {
                self.backings.discard(key);
            } else {
                self.backings.unmap(key);
            }
            if let Some(presenter) = presenter {
                fx.send(presenter, pid, ServerMessage::WindowGone { wid: key.1 });
            }
        }
        if !released.is_empty() {
            self.stacking.retain(&self.windows);
            fx.redraw = true;
        }
        if !released.is_empty() || bar_changed {
            self.layout_status(None, &mut fx);
        }
        if !self.sessions.is_connected(pid) {
            self.sessions.forget(pid);
            self.drop_pages(pid, &mut fx);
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

    /// Answer a window list request.
    pub fn complete_window_list(
        &mut self,
        request: &WindowListRequest,
        result: Result<(), ScreenshotError>,
    ) -> Effects {
        let mut fx = Effects::default();
        let reply = ServerMessage::WindowList {
            seq: request.seq,
            result,
            count: request.count,
        };
        self.notify(request.pid, reply, &mut fx);
        fx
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
        self.sessions.key_focus = None;
        tracing::info!(pid = pid.0, ?previous, "app activated");
        // The bar follows the front app unless it is a UI element, which never owns it.
        if !self.sessions.is_ui_element(pid)
            && let Some(client) = self.sessions.client_for(pid)
            && self.menu_bars.set_owner(client)
        {
            tracing::debug!(pid = pid.0, cid = client.0, "menu bar owner");
            // The owner's record decides how much of the bar the status items get.
            self.layout_status(None, fx);
        }
        if let Some(previous) = previous {
            self.notify(previous, ServerMessage::AppActivate { active: false }, fx);
        }
        self.notify(pid, ServerMessage::AppActivate { active: true }, fx);
        true
    }
}
