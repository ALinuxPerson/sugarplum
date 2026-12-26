//! The server: its state, what the compositor calls when a client connects, sends something or leaves and when there is
//! input, and how what happened becomes messages.

use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::{FxHashMap, FxHashSet};
use sugarplum_ipc::{ClientMessage, ServerMessage};
use sugarplum_keyboard::KeyTranslation;
use sugarplum_models::{
    ConnectionId, DesktopPoint, DesktopSize, DisplayConfig, DisplayScale, DisplayUuid, HostTime,
    Pid, RefreshRate, SpaceId, SpaceMask, SpaceType, StructuralRegionId, SurfaceId, SymbolicHotKey,
    WindowId, WindowRole,
};
use sugarplum_skylight_protocol::connection::{ServiceRequestId, SessionUser};
use sugarplum_skylight_protocol::transaction::Opcode;

use crate::background::Background;
use crate::color_spaces::ColorSpaces;
use crate::display_description::DisplayDescription;
use crate::groups::OrderingGroups;
use crate::input::{Keyboard, Target};
use crate::key_focus::KeyFocusStack;
use crate::mach::{
    Clients, FrontReports, MachConnection, MachWindow, Memory, Outgoing, SessionState, WindowState,
    tools,
};
use crate::menu_bar::{self, MenuBars};
use crate::pointer::Pointer;
use crate::sessions::Sessions;
use crate::spaces::Spaces;
use crate::stacking::Stacking;
use crate::status_items::StatusItems;
use crate::structural_regions::StructuralRegion;
use crate::window::Windows;
use crate::{Backings, DockPlace, Event, Input, MenuBarView, Window, WindowKey};

/// How often a fade wants a new frame: about 34 ms, as Big Sur's WindowServer steps its fades.
pub const FADE_STEP: std::time::Duration = std::time::Duration::from_millis(34);

/// What stays fixed for a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// The logical desktop size.
    pub desktop: DesktopSize,
    /// Backing pixels per desktop point.
    pub scale: DisplayScale,
    /// Report Ctrl+Alt+F1..F12 and Ctrl+Alt+Backspace as [`Hotkey`](crate::Hotkey)s instead of
    /// forwarding them.
    pub hotkeys: bool,
}

impl Config {
    /// The virtual display mode of the session.
    pub(crate) const fn display(&self) -> DisplayConfig {
        DisplayConfig {
            size: self.desktop,
            refresh: RefreshRate(60),
            scale: self.scale,
        }
    }
}

/// A session: its windows, Spaces, pointer, menu bar and connections.
///
/// What changes it returns what the clients are to be told of the change. The rest is for reading.
pub struct WindowServer<B> {
    pub(crate) config: Config,
    pub(crate) backings: B,
    pub(crate) windows: Windows,
    pub(crate) stacking: Stacking,
    pub(crate) groups: OrderingGroups,
    pub(crate) spaces: Spaces,
    pub(crate) pointer: Pointer,
    pub(crate) keyboard: Keyboard,
    pub(crate) background: Background,
    pub(crate) sessions: Sessions,
    pub(crate) key_focus: KeyFocusStack,
    pub(crate) menu_bars: MenuBars,
    pub(crate) status_items: StatusItems,
    /// The number of the next surface, whichever window it is for. None is used twice, so a late request cannot reach
    /// another surface than it meant.
    pub(crate) next_surface: SurfaceId,
    /// The connection that speaks for the whole session, which is Dock's ([`WindowServer::claim_universal_owner`]).
    pub(crate) universal_owner: Option<ConnectionId>,
    /// Where the Dock is, as the connection says that `set_dock_place` was last called for.
    pub(crate) dock_place: Option<(ConnectionId, DockPlace)>,
    /// The latest time the caller gave the server: the timestamp of events that no input stamped, such as an app's activation.
    pub(crate) clock: HostTime,
    /// The user the compositor runs as, which the session dictionary names (`CopySessionClientDictionary`). This crate does
    /// no I/O: the compositor looks it up.
    pub(crate) session_user: SessionUser,
    /// What is kept for each connection.
    pub(crate) clients: Clients,
    /// What is kept for each window that a Mach request made or changed.
    pub(crate) window_states: FxHashMap<WindowKey, WindowState>,
    /// Connections that present buffers for their process's windows, and the process (`ClientMessage::Present`).
    pub(crate) presenters: FxHashMap<ConnectionId, Pid>,
    /// The memory objects that the relay owns.
    pub(crate) memory: Memory,
    /// What the session's special clients have said about it.
    pub(crate) session: SessionState,
    /// The display configuration clients were last told of, with the seeds they send back.
    pub(crate) display_description: DisplayDescription,
    /// The color spaces clients registered, for the whole session.
    pub(crate) color_spaces: ColorSpaces,
    /// The structural regions clients added, by id, and the next id to hand out.
    pub(crate) structural: BTreeMap<StructuralRegionId, StructuralRegion>,
    pub(crate) next_structural_id: StructuralRegionId,
    /// What keys type in the clients' events.
    pub(crate) key_translation: KeyTranslation,
    /// The symbolic hot keys that a client turned off, for the whole session. Nothing here presses one yet.
    pub(crate) disabled_hot_keys: BTreeSet<SymbolicHotKey>,
    /// What LaunchServices is told about the front app, through the relay.
    pub(crate) front_reports: FrontReports,
    /// The next number for a show or hide request queued for an application.
    pub(crate) next_service_request: ServiceRequestId,
    /// The opcodes of transaction operations that were met and are not read, each logged once.
    pub(crate) unread_opcodes: FxHashSet<Opcode>,
}

impl<B: Backings> WindowServer<B> {
    /// An empty session of the user `session_user`.
    pub fn new(config: Config, session_user: SessionUser, backings: B) -> Self {
        let keyboard = Keyboard::new(config.hotkeys);
        let display_description = DisplayDescription::new(config.display());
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
            clock: HostTime::default(),
            session_user,
            clients: Clients::default(),
            window_states: FxHashMap::default(),
            presenters: FxHashMap::default(),
            memory: Memory::default(),
            session: SessionState::default(),
            display_description,
            color_spaces: ColorSpaces::default(),
            structural: BTreeMap::new(),
            next_structural_id: StructuralRegionId(1),
            key_translation: KeyTranslation::default(),
            disabled_hot_keys: BTreeSet::new(),
            front_reports: FrontReports::default(),
            next_service_request: ServiceRequestId(1),
            unread_opcodes: FxHashSet::default(),
        }
    }

    /// Add a client socket. `None` once connection IDs run out.
    pub fn connect(&mut self) -> Option<ConnectionId> {
        let client = self.sessions.connect()?;
        self.clients.add(client);
        Some(client)
    }

    /// Handle one message from a client.
    pub fn handle(&mut self, client: ConnectionId, message: ClientMessage) -> Outgoing {
        let fx = if let Some(&presenting) = self.presenters.get(&client)
            && !matches!(message, ClientMessage::Present { .. })
        {
            self.presenter_message(client, presenting, message)
        } else {
            match message {
                ClientMessage::Present { pid } => self.attach_presenter(client, pid),
                // The relay's control socket carries requests of many processes and has no pid of its own; a connection socket
                // has the pid its `NewConnectionPort` named. So a Mach request names its sender, is checked against the
                // socket's pid (if it has one) in `mach_request`, and binds none.
                ClientMessage::MachRequest {
                    pid,
                    token,
                    port,
                    msgh_id,
                    payload,
                } => self.mach_request(client, pid, token, port, msgh_id, &payload),
                ClientMessage::MachMemoryData { token, bytes } => {
                    self.memory_data(client, token, bytes.as_deref())
                }
                ClientMessage::MachFrontAppReported { token, outcome } => {
                    self.front_app_reported(client, token, outcome)
                }
                ClientMessage::Screenshot { name, flags } => {
                    tools::request_screenshot(client, name, flags)
                }
                ClientMessage::WindowList { name } => self.request_window_list(client, name),
                ClientMessage::Flush { wid, .. } => {
                    peer_warn!(
                        self,
                        client,
                        "frame of no presenter",
                        cid = client.0,
                        wid = wid.0,
                        "frame of a connection that is no presenter dropped"
                    );
                    Outgoing::default()
                }
            }
        };
        debug_assert!(
            fx.events.is_empty(),
            "a handler did not call `tell_clients` after an operation"
        );
        fx
    }

    /// Remove a client and its windows.
    pub fn disconnect(&mut self, client: ConnectionId) -> Outgoing {
        let mut fx = Outgoing::default();
        self.front_report_client_left(client, &mut fx.deliveries);
        self.memory.forget(client);
        if let Some(presenting) = self.presenters.remove(&client) {
            self.client_backing_presenter_left(presenting);
        }
        self.structural.retain(|_, region| region.owner != client);
        self.session.forget(client);
        self.clients.remove(client);
        let pid = self.pid_of(client);
        self.remove_connection(client, &mut fx);
        self.tell_clients(&mut fx);
        // A presenter goes with its process's last connection, after it was told of the windows that went.
        if let Some(pid) = pid
            && !self.clients.has_mach_connection(pid)
        {
            self.presenters.retain(|_, presenting| *presenting != pid);
        }
        fx
    }

    /// Route input that happened at `timestamp`.
    pub fn input(&mut self, input: Input, timestamp: HostTime) -> Outgoing {
        let mut fx = self.route_input(input, timestamp);
        self.tell_clients(&mut fx);
        self.write_cursor_location(&mut fx);
        fx
    }

    /// What a Mach client has told the server and made it hold, or `None` for a connection that is no app's.
    pub fn mach_connection(&self, client: ConnectionId) -> Option<&MachConnection> {
        self.clients.mach(client)
    }

    /// What only Apple's SkyLight sets on a window, or `None` for one that no Mach request made or changed.
    pub fn mach_window(&self, key: WindowKey) -> Option<&MachWindow> {
        self.window_states.get(&key).map(|state| &state.attributes)
    }

    /// The structural regions clients added, in id order.
    pub fn structural_regions(
        &self,
    ) -> impl Iterator<Item = (StructuralRegionId, &StructuralRegion)> {
        self.structural.iter().map(|(&id, region)| (id, region))
    }

    /// Whether a connection is a presenter, which no app pid is bound to.
    pub fn is_presenter(&self, client: ConnectionId) -> bool {
        self.presenters.contains_key(&client)
    }

    /// Queue messages about what happened. Call it after each operation that takes an [`Outgoing`], so that a client has what
    /// follows from its request by the time it is answered.
    pub(crate) fn tell_clients(&mut self, fx: &mut Outgoing) {
        let mut events = std::mem::take(&mut fx.events);
        // Big Sur tells of every item a call shows or hides before it tells where any of them is.
        events.sort_by_key(|event| !matches!(event, Event::StatusItemShown { .. }));
        for event in events {
            match event {
                Event::Input { to, pid, event } => {
                    self.queue_input(to, pid, &event, &mut fx.deliveries);
                }
                Event::AppActivation { to, pid, active } => {
                    self.queue_activation(to, pid, active, &mut fx.deliveries);
                }
                Event::StatusItemShown { key, owner, shown } => {
                    self.status_item_shown(key, owner, shown, fx);
                }
                Event::StatusItemPlaced { key, owner, rect } => {
                    self.queue_window_moved(key, owner, rect, &mut fx.deliveries);
                }
                Event::KeyFocus(notice) => self.key_focus_changed(notice, fx),
                Event::WindowResized { key, size } => self.client_backing_resized(key, size, fx),
                Event::WindowReleased { key, owner } => self.window_released(key, owner, fx),
                Event::ProcessLeft(pid) => self.drop_pages(pid, fx),
            }
        }
    }

    /// A window is gone: its memory objects and structural regions go too, and its presenter is told.
    fn window_released(&mut self, key: WindowKey, owner: ConnectionId, fx: &mut Outgoing) {
        let (pid, wid) = key;
        // The objects of a connection that closed went with its socket.
        if let Some(state) = self.window_states.remove(&key)
            && self.pid_of(owner).is_some()
        {
            if let Some(page) = state.state_page {
                self.memory_destroy(owner, page, fx);
            }
            self.release_client_backing(key, owner, &state.backing, fx);
        }
        if let Some(presenter) = self.presenter_of(pid) {
            fx.send(presenter, ServerMessage::WindowGone { wid });
        }
        self.structural.retain(|_, region| region.wid != wid);
    }

    /// What is kept for a window, made if it is the first of it. `None` for a window that does not exist.
    pub(crate) fn window_state(&mut self, key: WindowKey) -> Option<&mut WindowState> {
        let owner = self.window(key)?.owner();
        Some(
            self.window_states
                .entry(key)
                .or_insert_with(|| WindowState::new(owner)),
        )
    }

    /// The logical desktop size.
    pub const fn desktop(&self) -> DesktopSize {
        self.config.desktop
    }

    /// The virtual display mode announced to connecting clients.
    pub const fn display(&self) -> DisplayConfig {
        self.config.display()
    }

    /// The window pixels.
    pub const fn backings(&self) -> &B {
        &self.backings
    }

    /// Where the pointer is.
    pub const fn pointer_position(&self) -> DesktopPoint {
        self.pointer.position
    }

    /// Where to draw the cursor: at the pointer, or `None` while an app hides it.
    pub fn cursor_position(&self) -> Option<DesktopPoint> {
        self.pointer.cursor()
    }

    /// Hide the cursor for the app `pid` until the pointer next moves to another place, as an app asks while the user types.
    /// Only the front app may: nothing happens for another. Returns whether the screen changed.
    pub(crate) fn obscure_cursor(&mut self, pid: Pid) -> bool {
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
    pub(crate) fn owns_window(&self, client: ConnectionId, pid: Pid, wid: WindowId) -> bool {
        self.windows
            .get((pid, wid))
            .is_some_and(|win| win.owner == client)
    }

    /// Whether `client` may change the window `wid` of process `pid`: its owner, or the universal owner
    /// ([`Self::is_universal_owner`]) if the window is of another connection of its own process.
    ///
    /// On Big Sur the universal owner may change every window. The one that we know, Dock, only does so to its own.
    pub(crate) fn may_change_window(&self, client: ConnectionId, pid: Pid, wid: WindowId) -> bool {
        self.owns_window(client, pid, wid)
            || (self.is_universal_owner(client) && self.windows.contains((pid, wid)))
    }

    /// Make `client` the session's universal owner, until it disconnects. Returns whether it is: there is only one.
    pub(crate) fn claim_universal_owner(&mut self, client: ConnectionId) -> bool {
        *self.universal_owner.get_or_insert(client) == client
    }

    /// Whether `client` is the session's universal owner, a connection that speaks for the whole session: Dock's.
    pub(crate) fn is_universal_owner(&self, client: ConnectionId) -> bool {
        self.universal_owner == Some(client)
    }

    /// Every window, on screen or not, front to back.
    pub(crate) fn windows_front_to_back(&self) -> Vec<&Window> {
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
        self.spaces.name(space)
    }

    /// The Space a display shows, or `None` if there is no such display. [`DisplayUuid::MAIN`] is the one display too.
    pub(crate) fn current_space(&self, display: DisplayUuid) -> Option<SpaceId> {
        self.spaces.is_display(display).then_some(SpaceId::USER)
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
    pub(crate) fn is_bar_image(&self, win: &Window) -> bool {
        self.menu_bars.names_image(win.owner, win.wid())
    }

    /// The connection that owns the menu bar and gets its events: the front app's, if it is connected.
    pub(crate) fn menu_bar_owner(&self) -> Option<ConnectionId> {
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
        self.clock = self.clock.max(now);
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

    /// The window that receives a click at this point. The menu bar is not a window here.
    pub fn window_at(&self, point: DesktopPoint) -> Option<WindowKey> {
        self.visible_windows()
            .rev()
            .find(|win| self.hits(win, point))
            .map(Window::key)
    }

    /// Whether a process has a connection that has not closed.
    pub fn is_connected(&self, pid: Pid) -> bool {
        self.sessions.is_connected(pid)
    }

    /// The process a connection is of, or `None` for one that has not named it yet.
    pub fn pid_of(&self, client: ConnectionId) -> Option<Pid> {
        self.sessions.pid_of(client)
    }

    /// Make a connection one of a process. `false`, changing nothing, if `pid` is none or if the connection is one of a process
    /// already.
    pub(crate) fn register(&mut self, client: ConnectionId, pid: Pid) -> bool {
        self.sessions.register(client, pid)
    }

    /// Remove a connection and its windows.
    pub(crate) fn remove_connection(&mut self, client: ConnectionId, fx: &mut Outgoing) {
        let Some(pid) = self.sessions.disconnect(client) else {
            return;
        };
        self.universal_owner.take_if(|owner| *owner == client);
        self.dock_place.take_if(|(owner, _)| *owner == client);
        self.spaces.forget_connection(client);
        self.background.remove_client(client);
        self.key_focus_disconnected(client, fx);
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
            self.backings.discard(key);
            fx.events.push(Event::WindowReleased { key, owner: client });
        }
        if !released.is_empty() {
            self.stacking.retain(&self.windows);
            self.status_items.retain(|key| self.windows.contains(key));
            fx.redraw = true;
        }
        if !released.is_empty() || bar_changed {
            self.layout_status(None, fx);
        }
        if !self.sessions.is_connected(pid) {
            fx.events.push(Event::ProcessLeft(pid));
            if self.sessions.active == Some(pid) {
                self.sessions.active = None;
                if let Some((next, _)) = self.front_window() {
                    self.activate(next, fx);
                } else {
                    self.key_focus_front_changed(fx);
                }
                fx.redraw = true;
            }
        }
    }

    /// Give an app the menu bar and keyboard. `false` if it already had them.
    pub(crate) fn activate(&mut self, pid: Pid, fx: &mut Outgoing) -> bool {
        if self.sessions.active == Some(pid) {
            return false;
        }
        let previous = self.sessions.active.replace(pid);
        self.sessions.key_focus = None;
        tracing::info!(pid = pid.0, ?previous, "app activated");
        self.key_focus_front_changed(fx);
        // The bar follows the front app.
        if let Some(client) = self.sessions.client_for(pid)
            && self.menu_bars.set_owner(client)
        {
            tracing::debug!(pid = pid.0, cid = client.0, "menu bar owner");
            // The owner's record decides how much of the bar the status items get.
            self.layout_status(None, fx);
        }
        let told = previous.map(|previous| (previous, false));
        for (pid, active) in told.into_iter().chain([(pid, true)]) {
            if let Some(to) = self.sessions.client_for(pid) {
                fx.events.push(Event::AppActivation { to, pid, active });
            }
        }
        true
    }
}
