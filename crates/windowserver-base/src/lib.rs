//! The WindowServer state machine: windows, stacking, Spaces, pointer, keyboard
//! and client sessions, with no I/O.
//!
//! The caller owns the sockets, the shared-memory mappings, the clock and the
//! screen. It passes in client messages and input, and carries out the
//! [`Effects`] that come back.

#![forbid(unsafe_code)]

mod background;
mod backing;
mod changes;
mod groups;
mod input;
mod key_focus;
mod menu_bar;
mod operations;
mod pointer;
mod requests;
mod screenshot;
mod sessions;
mod spaces;
mod stacking;
mod status_items;
mod surfaces;
mod transform;
mod window;
mod window_list;

use sugarplum_models::{
    ConnectionId, DesktopPoint, DesktopSize, DisplayConfig, DisplayScale, DisplayUuid, HostTime,
    Pid, RefreshRate, ScreenshotError, Seq, SpaceId, SpaceMask, SpaceType, SurfaceId, WindowId,
    WindowRole,
};
use sugarplum_protocol::ServerMessage;

pub use backing::Backings;
pub use changes::{Change, ChangeKind};
pub use input::{HitStart, Hotkey, Input, WindowHit, is_modifier};
pub use key_focus::{KeyFocusEvent, KeyFocusHolder, KeyFocusNotice};
pub use menu_bar::MenuBarView;
pub use operations::DockPlace;
pub use screenshot::ScreenshotRequest;
pub use sessions::BufferOwner;
pub use surfaces::{Surface, SurfaceContent, SurfaceState};
pub use transform::{TransformError, WindowTransform};
pub use window::{Window, WindowKey};
pub use window_list::WindowListRequest;

use background::Background;
use groups::OrderingGroups;
use input::{Keyboard, Target};
use key_focus::KeyFocusStack;
use menu_bar::MenuBars;
use pointer::Pointer;
use sessions::Sessions;
use spaces::Spaces;
use stacking::Stacking;
use status_items::StatusItems;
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
    /// What changed that a layer around the server may keep state of its own for, in order. Ignoring it is harmless.
    pub changes: Vec<Change>,
}

impl Effects {
    /// Add a message with no payload.
    pub fn send(&mut self, to: ConnectionId, pid: Pid, message: ServerMessage) {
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
    background: Background,
    sessions: Sessions,
    key_focus: KeyFocusStack,
    menu_bars: MenuBars,
    status_items: StatusItems,
    /// The number of the next surface, whichever window it is for. None is used twice, so a late request cannot reach
    /// another surface than it meant.
    next_surface: SurfaceId,
    /// The connection that speaks for the whole session, which is Dock's ([`WindowServer::claim_universal_owner`]).
    universal_owner: Option<ConnectionId>,
    /// Where the Dock is, as the connection says that `set_dock_place` was last called for.
    dock_place: Option<(ConnectionId, DockPlace)>,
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
            background: Background::default(),
            sessions: Sessions::default(),
            key_focus: KeyFocusStack::default(),
            menu_bars: MenuBars::default(),
            status_items: StatusItems::default(),
            next_surface: SurfaceId(1),
            universal_owner: None,
            dock_place: None,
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

    /// Where to draw the cursor: at the pointer, or `None` while an app hides it ([`Self::obscure_cursor`]).
    pub fn cursor_position(&self) -> Option<DesktopPoint> {
        self.pointer.cursor()
    }

    /// Hide the cursor for the app `pid` until the pointer next moves to another place, as an app asks while the user types.
    /// Only the front app may: nothing happens for another. Returns whether the screen changed.
    pub fn obscure_cursor(&mut self, pid: Pid) -> bool {
        self.sessions.active == Some(pid) && self.pointer.obscure()
    }

    /// The app that has the menu bar and keyboard.
    pub const fn active_pid(&self) -> Option<Pid> {
        self.sessions.active
    }

    /// The window with this key.
    pub fn window(&self, key: WindowKey) -> Option<&Window> {
        self.windows.get(key)
    }

    /// The window with this number, whichever process owns it.
    pub fn find_window(&self, wid: WindowId) -> Option<&Window> {
        self.windows.find(wid)
    }

    /// Whether `client` owns the window `wid` of process `pid`.
    pub fn owns_window(&self, client: ConnectionId, pid: Pid, wid: WindowId) -> bool {
        self.windows
            .get((pid, wid))
            .is_some_and(|win| win.owner == client)
    }

    /// Whether `client` may change the window `wid` of process `pid`: its owner, or the universal owner
    /// ([`Self::claim_universal_owner`]) if the window is of another connection of its own process.
    ///
    /// On Big Sur the universal owner may change every window. The one that we know, Dock, only does so to its own.
    pub fn may_change_window(&self, client: ConnectionId, pid: Pid, wid: WindowId) -> bool {
        self.owns_window(client, pid, wid)
            || (self.is_universal_owner(client) && self.windows.contains((pid, wid)))
    }

    /// Make `client` the session's universal owner, until it disconnects. Returns whether it is: there is only one.
    pub fn claim_universal_owner(&mut self, client: ConnectionId) -> bool {
        *self.universal_owner.get_or_insert(client) == client
    }

    /// Whether `client` is the universal owner ([`Self::claim_universal_owner`]).
    pub fn is_universal_owner(&self, client: ConnectionId) -> bool {
        self.universal_owner == Some(client)
    }

    /// Every window, on screen or not, front to back.
    pub fn windows_front_to_back(&self) -> Vec<&Window> {
        self.stacking.front_to_back(&self.windows)
    }

    /// The windows that are ordered together with this one, itself included, top to bottom. None for a window in no group.
    pub fn ordering_group(&self, key: WindowKey) -> Vec<WindowId> {
        let group = self.groups.bottom_to_top(key);
        if group.len() == 1 {
            return Vec::new();
        }
        group.into_iter().rev().map(|(_, wid)| wid).collect()
    }

    /// The Spaces that match a mask.
    pub fn spaces(&self, mask: SpaceMask) -> Vec<SpaceId> {
        self.spaces.list(mask)
    }

    /// The Spaces that match a mask and hold any of these windows.
    pub fn spaces_for_windows(&self, mask: SpaceMask, windows: &[WindowId]) -> Vec<SpaceId> {
        self.spaces.spaces_for_windows(mask, windows)
    }

    /// A Space's type, or `None` if there is no such Space.
    pub fn space_type(&self, space: SpaceId) -> Option<SpaceType> {
        self.spaces.kind(space)
    }

    /// A Space's name, empty if it was given none, or `None` if there is no such Space.
    pub fn space_name(&self, space: SpaceId) -> Option<&str> {
        self.spaces.name(space).ok().map(Option::unwrap_or_default)
    }

    /// The Space a display shows, or `None` if there is no such display. [`DisplayUuid::MAIN`] is the one display too.
    pub fn current_space(&self, display: DisplayUuid) -> Option<SpaceId> {
        self.spaces
            .is_display(display)
            .then(|| self.spaces.current())
    }

    /// The window that has a role on a display.
    pub fn role_window(&self, display: DisplayUuid, role: WindowRole) -> Option<WindowId> {
        self.spaces
            .is_display(display)
            .then(|| self.spaces.role_window(role))?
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

    /// The connection that owns the menu bar and gets its events: the front app's, if it is connected.
    pub fn menu_bar_owner(&self) -> Option<ConnectionId> {
        self.target_owner(Target::Bar(self.menu_bars.owner()))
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
            rtl: false,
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
        view.rtl = record.rtl;
        view
    }

    /// Whether a window's opacity is changing, so the screen changes with time and wants a frame every
    /// [`FADE_STEP`] until it is over.
    pub fn fading(&self) -> bool {
        self.windows.iter().any(Window::has_fade)
    }

    /// Move the fades to `now`. The first call after a fade began is when it
    /// starts, so a frame is drawn at the opacity it starts from first. Returns whether anything changed.
    pub fn tick(&mut self, now: HostTime) -> bool {
        let mut changed = false;
        for win in self.windows.iter_mut() {
            if win.has_fade() {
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

    /// The window that receives a click at this point. The menu bar is not a window here;
    /// [`Self::hit_test`] has it.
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

    /// Whether a client socket has named this process and not yet closed.
    pub fn is_connected(&self, pid: Pid) -> bool {
        self.sessions.is_connected(pid)
    }

    /// The process a connection named.
    pub fn pid_of(&self, client: ConnectionId) -> Option<Pid> {
        self.sessions.pid_of(client)
    }

    /// Whether a connection takes part in the session ([`WindowServer::register`]).
    pub fn is_registered(&self, client: ConnectionId) -> bool {
        self.sessions.is_registered(client)
    }

    /// The connections that take part in the session with the process each named, in connection order.
    pub fn registered(&self) -> impl Iterator<Item = (ConnectionId, Pid)> {
        self.sessions.registered()
    }

    /// Register a client: bind it to the process it names, as every message does, and mark it as taking part
    /// in the session. Every protocol's handshake does exactly this and differs only in `buffers`, which the
    /// first registration decides. `false` if the client names another process than before, in which case
    /// nothing changed.
    pub fn register(&mut self, client: ConnectionId, pid: Pid, buffers: BufferOwner) -> bool {
        if !self.identify(client, pid) {
            return false;
        }
        self.sessions.register(client, buffers);
        true
    }

    /// Remove a client and its windows.
    pub fn disconnect(&mut self, client: ConnectionId) -> Effects {
        let mut fx = Effects::default();
        let buffers = self.sessions.buffers_of(client);
        let Some(pid) = self.sessions.disconnect(client) else {
            return fx;
        };
        self.universal_owner.take_if(|owner| *owner == client);
        self.dock_place.take_if(|(owner, _)| *owner == client);
        self.spaces.forget_connection(client);
        self.background.remove_client(client);
        self.key_focus_disconnected(client, &mut fx);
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
            self.drop_buffer(key, buffers);
            fx.report(ChangeKind::WindowReleased { key, owner: client });
        }
        if !released.is_empty() {
            self.stacking.retain(&self.windows);
            self.status_items.retain(|key| self.windows.contains(key));
            fx.redraw = true;
        }
        if !released.is_empty() || bar_changed {
            self.layout_status(None, &mut fx);
        }
        if !self.sessions.is_connected(pid) {
            self.sessions.forget(pid);
            fx.report(ChangeKind::ProcessLeft(pid));
            if self.sessions.active == Some(pid) {
                self.sessions.active = None;
                if let Some((next, _)) = self.front_window() {
                    self.activate(next, &mut fx);
                } else {
                    self.key_focus_front_changed(&mut fx);
                }
                fx.redraw = true;
            }
        }
        fx
    }

    /// Drop the pixels of a window that is gone, and its buffer file if that is the server's to remove.
    fn drop_buffer(&mut self, key: WindowKey, buffers: BufferOwner) {
        match buffers {
            BufferOwner::Client => self.backings.unmap(key),
            BufferOwner::Server => self.backings.discard(key),
        }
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
        self.key_focus_front_changed(fx);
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
