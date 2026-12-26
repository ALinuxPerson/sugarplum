//! The server: its state, what the compositor calls when a client connects, sends something or leaves and when there is
//! input, and how what happened becomes messages.

use sugarplum_ipc::{ClientMessage, ServerMessage};
use sugarplum_models::{
    ConnectionId, DesktopPoint, DesktopSize, DisplayConfig, DisplayScale, DisplayUuid, HostTime,
    Pid, RefreshRate, SpaceId, SpaceMask, SpaceType, StructuralRegionId, WindowId, WindowRole,
};
use sugarplum_skylight_protocol::session::SessionUser;

use crate::background::Background;
use crate::color_spaces::ColorSpaces;
use crate::connection::Connections;
use crate::cursors::Cursors;
use crate::display_description::DisplayDescription;
use crate::focus::Focus;
use crate::front_report::FrontReports;
use crate::hot_keys::HotKeys;
use crate::input::{Keyboard, Target};
use crate::memory::Memory;
use crate::menu_bar::{self, MenuBars};
use crate::pointer::Pointer;
use crate::scene::Scene;
use crate::session::SessionState;
use crate::spaces::Spaces;
use crate::status_items::StatusItems;
use crate::structural_regions::{StructuralRegion, StructuralRegions};
use crate::{
    AppConnection, Backings, Event, Input, MenuBarView, Outgoing, Window, WindowKey, tools,
};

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
    /// The windows and their order.
    pub(crate) scene: Scene,
    pub(crate) spaces: Spaces,
    pub(crate) pointer: Pointer,
    pub(crate) keyboard: Keyboard,
    pub(crate) background: Background,
    pub(crate) connections: Connections,
    pub(crate) focus: Focus,
    pub(crate) menu_bars: MenuBars,
    pub(crate) status_items: StatusItems,
    /// The latest time the caller gave the server: the timestamp of events that no input stamped, such as an app's activation.
    pub(crate) clock: HostTime,
    /// The memory objects that the relay owns.
    pub(crate) memory: Memory,
    /// The session's user, and what its special clients have said about it.
    pub(crate) session: SessionState,
    /// The display configuration clients were last told of, with the seeds they send back.
    pub(crate) display_description: DisplayDescription,
    /// The color spaces clients registered, for the whole session.
    pub(crate) color_spaces: ColorSpaces,
    /// The structural regions clients added, and the ids they reserved for them.
    pub(crate) structural_regions: StructuralRegions,
    /// The symbolic hot keys that are off, and the special keys that processes hold.
    pub(crate) hot_keys: HotKeys,
    /// The cursors clients registered, for the whole session.
    pub(crate) cursors: Cursors,
    /// What LaunchServices is told about the front app, through the relay.
    pub(crate) front_reports: FrontReports,
}

impl<B: Backings> WindowServer<B> {
    /// An empty session of the user `session_user`.
    pub fn new(config: Config, session_user: SessionUser, backings: B) -> Self {
        let keyboard = Keyboard::new(config.hotkeys);
        let display_description = DisplayDescription::new(config.display());
        Self {
            config,
            backings,
            scene: Scene::default(),
            spaces: Spaces::default(),
            pointer: Pointer::default(),
            keyboard,
            background: Background::default(),
            connections: Connections::default(),
            focus: Focus::default(),
            menu_bars: MenuBars::default(),
            status_items: StatusItems::default(),
            clock: HostTime::default(),
            memory: Memory::default(),
            session: SessionState::new(session_user),
            display_description,
            color_spaces: ColorSpaces::default(),
            structural_regions: StructuralRegions::default(),
            hot_keys: HotKeys::default(),
            cursors: Cursors::default(),
            front_reports: FrontReports::default(),
        }
    }

    /// Add a client socket, which the process `peer` opened. `None` once connection IDs run out.
    ///
    /// `peer` is what the caller found out about the socket itself, not what the client says, and `None` if it couldn't. A
    /// client presents frames for that process only (`ClientMessage::Present`), so one of an unknown process for none.
    pub fn connect(&mut self, peer: Option<Pid>) -> Option<ConnectionId> {
        self.connections.connect(peer)
    }

    /// Handle one message from a client.
    pub fn handle(&mut self, client: ConnectionId, message: ClientMessage) -> Outgoing {
        let fx = if let Some(presenting) = self.connections.presents_for(client)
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

    /// Remove a client and everything that goes with it.
    pub fn disconnect(&mut self, client: ConnectionId) -> Outgoing {
        let mut fx = Outgoing::default();
        self.front_report_client_left(client, &mut fx.deliveries);
        // Every field is named, so that a new one does not compile until someone decides what a closed connection means for
        // it.
        let Self {
            memory,
            structural_regions,
            hot_keys,
            session,
            spaces,
            background,
            // These also change what clients are told or what is drawn, so `front_report_client_left`,
            // `client_backing_presenter_left` and `remove_connection` see to them.
            front_reports: _,
            connections: _,
            focus: _,
            menu_bars: _,
            scene: _,
            status_items: _,
            backings: _,
            // What these hold stays when a connection closes.
            config: _,
            pointer: _,
            keyboard: _,
            cursors: _,
            display_description: _,
            color_spaces: _,
            clock: _,
        } = self;
        memory.forget(client);
        structural_regions.forget_connection(client);
        hot_keys.forget_connection(client);
        session.forget(client);
        spaces.forget_connection(client);
        background.remove_client(client);
        if let Some(presenting) = self.connections.presents_for(client) {
            self.client_backing_presenter_left(presenting);
        }
        self.remove_connection(client, &mut fx);
        self.tell_clients(&mut fx);
        fx
    }

    /// Route input that happened at `timestamp`.
    pub fn input(&mut self, input: Input, timestamp: HostTime) -> Outgoing {
        let mut fx = self.route_input(input, timestamp);
        self.tell_clients(&mut fx);
        self.write_cursor_location(&mut fx);
        fx
    }

    /// What a client has told the server and made it hold, or `None` for a connection that is no app's.
    pub fn app_connection(&self, client: ConnectionId) -> Option<&AppConnection> {
        self.connections.app(client)
    }

    /// The structural regions clients added, in id order.
    pub fn structural_regions(
        &self,
    ) -> impl Iterator<Item = (StructuralRegionId, &StructuralRegion)> {
        self.structural_regions.iter()
    }

    /// Whether a connection is a presenter, which no app pid is bound to.
    pub fn is_presenter(&self, client: ConnectionId) -> bool {
        self.connections.presents_for(client).is_some()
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
                Event::WindowReleased(win) => self.window_released(&win, fx),
                Event::ProcessLeft(pid) => {
                    self.drop_pages(pid, fx);
                    self.detach_presenter(pid);
                }
            }
        }
    }

    /// A window is gone: its memory objects and structural regions go too, and its presenter is told.
    fn window_released(&mut self, win: &Window, fx: &mut Outgoing) {
        let (pid, wid) = win.key();
        let owner = win.owner();
        // The objects of a connection that closed went with its socket.
        if self.pid_of(owner).is_some() {
            let backing = &win.client_backing;
            let objects = [win.state_page, backing.info, backing.pixels];
            for object in objects.into_iter().flatten() {
                self.memory_destroy(owner, object, fx);
            }
            let _ = self.memory.take_deferred(owner, win.key());
        }
        if let Some(presenter) = self.connections.presenter_of(pid) {
            fx.send(presenter, ServerMessage::WindowGone { wid });
        }
        self.structural_regions.forget_window(wid);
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
        self.pointer.position()
    }

    /// Where to draw the cursor: at the pointer, or `None` while an app hides it.
    pub fn cursor_position(&self) -> Option<DesktopPoint> {
        self.pointer.cursor()
    }

    /// Hide the cursor for the app `pid` until the pointer next moves to another place, as an app asks while the user types.
    /// Only the front app may: nothing happens for another. Returns whether the screen changed.
    pub(crate) fn obscure_cursor(&mut self, pid: Pid) -> bool {
        self.focus.active() == Some(pid) && self.pointer.obscure()
    }

    /// The app that has the menu bar and keyboard.
    pub const fn active_pid(&self) -> Option<Pid> {
        self.focus.active()
    }

    /// The window with this key.
    pub fn window(&self, key: WindowKey) -> Option<&Window> {
        self.scene.get(key)
    }

    /// The window with this number, whichever process owns it.
    pub fn find_window(&self, wid: WindowId) -> Option<&Window> {
        self.scene.find(wid)
    }

    /// Whether `client` owns the window `wid` of process `pid`.
    pub(crate) fn owns_window(&self, client: ConnectionId, pid: Pid, wid: WindowId) -> bool {
        self.scene
            .get((pid, wid))
            .is_some_and(|win| win.owner() == client)
    }

    /// Whether `client` may change the window `wid` of process `pid`: its owner, or the universal owner
    /// ([`Self::is_universal_owner`]) if the window is of another connection of its own process.
    ///
    /// On Big Sur the universal owner may change every window. The one that we know, Dock, only does so to its own.
    pub(crate) fn may_change_window(&self, client: ConnectionId, pid: Pid, wid: WindowId) -> bool {
        self.owns_window(client, pid, wid)
            || (self.is_universal_owner(client) && self.scene.contains((pid, wid)))
    }

    /// Make `client` the session's universal owner, until it disconnects. Returns whether it is: there is only one.
    pub(crate) fn claim_universal_owner(&mut self, client: ConnectionId) -> bool {
        self.session.claim_universal_owner(client)
    }

    /// Whether `client` is the session's universal owner, a connection that speaks for the whole session: Dock's.
    pub(crate) fn is_universal_owner(&self, client: ConnectionId) -> bool {
        self.session.is_universal_owner(client)
    }

    /// Every window, on screen or not, front to back.
    pub(crate) fn windows_front_to_back(&self) -> Vec<&Window> {
        self.scene.front_to_back()
    }

    /// The windows that are ordered together with this one, itself included, top to bottom. None for a window in no group.
    pub fn ordering_group(&self, key: WindowKey) -> Vec<WindowId> {
        let group = self.scene.group(key);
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
        self.scene.iter().filter(|win| {
            win.dirty && !win.rect().size.is_empty() && !win.backing_size().is_empty()
        })
    }

    /// Record that a window's latest frame reached the renderer. A window is
    /// not visible before its first one.
    pub fn mark_presented(&mut self, key: WindowKey) {
        if let Some(win) = self.scene.get_mut(key) {
            win.presented = true;
            win.dirty = false;
        }
    }

    /// The windows on screen, bottom first, not counting the menu bar the server draws itself.
    pub fn visible_windows(&self) -> impl DoubleEndedIterator<Item = &Window> {
        self.scene.visible().filter(|win| !self.is_bar_image(win))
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
        self.scene
            .drawn_below_menu_bar()
            .filter(|win| !self.is_bar_image(win))
    }

    /// The windows to draw over the menu bar, bottom first: those above the Dock's level, such as
    /// status items and menus.
    pub fn drawn_above_menu_bar(&self) -> impl DoubleEndedIterator<Item = &Window> {
        self.scene
            .drawn_above_menu_bar()
            .filter(|win| !self.is_bar_image(win))
    }

    /// Whether the window only holds menu bar pixels for the server to draw: one that its own
    /// connection named in `SLSSetMenuBars`. It is on no screen and takes no events.
    pub(crate) fn is_bar_image(&self, win: &Window) -> bool {
        self.menu_bars.names_image(win.owner(), win.wid())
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
            .connections
            .pid_of(client)
            .map(|pid| (pid, record.image_window));
        let image = image.filter(|&key| {
            record.image_window != WindowId::NONE
                && self.scene.get(key).is_some_and(|win| win.owner() == client)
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
        self.scene.fading()
    }

    /// Move the fades to `now`. The first call after a fade began is when it
    /// starts, so a frame is drawn at the opacity it starts from first. Returns whether anything changed.
    pub fn tick(&mut self, now: HostTime) -> bool {
        self.advance_clock(now);
        self.scene.tick(now)
    }

    /// Move the clock to `now`, unless it is past that: it never goes back.
    pub(crate) fn advance_clock(&mut self, now: HostTime) {
        self.clock = self.clock.max(now);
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
        self.connections.is_connected(pid)
    }

    /// The process a connection is of, or `None` for one that has not named it yet.
    pub fn pid_of(&self, client: ConnectionId) -> Option<Pid> {
        self.connections.pid_of(client)
    }

    /// Make a connection one of a process. `false`, changing nothing, if `pid` is none or if the connection is one of a process
    /// already.
    pub(crate) fn register(&mut self, client: ConnectionId, pid: Pid) -> bool {
        self.connections.register(client, pid)
    }
}

#[cfg(test)]
mod tests {
    use euclid::{Rect, point2, size2};
    use sugarplum_models::{
        ContextId, DesktopRect, DockOrientation, DockReason, EventMask, ProcessSerialNumber,
        StructuralRegionId, StructuralRegionType,
    };
    use sugarplum_skylight_protocol::connection::SpecialKey;
    use sugarplum_skylight_protocol::formats::region::Region;
    use sugarplum_skylight_protocol::shmem::GetEventShmem;

    use super::*;
    use crate::skylight::request::tests::{new_client, send, sender, server};
    use crate::structural_regions::IdError;
    use crate::{DockPlace, InputAction};

    const DOCK_PLACE: DockPlace = DockPlace {
        rect: Rect::new(point2(40.0, 730.0), size2(1200.0, 70.0)),
        reason: DockReason::NONE,
        orientation: DockOrientation::Bottom,
    };

    #[test]
    fn the_clock_is_at_the_latest_time_it_was_given() {
        let mut server = server();
        let _ = server.input(Input::ReleaseAll, HostTime::from_nanos(5));
        let _ = server.tick(HostTime::from_nanos(4));
        let _ = server.advance(HostTime::from_nanos(3));
        let _ = server.input(Input::ReleaseAll, HostTime::from_nanos(2));
        assert_eq!(server.clock, HostTime::from_nanos(5));
        let _ = server.tick(HostTime::from_nanos(6));
        assert_eq!(server.clock, HostTime::from_nanos(6));
    }

    /// A connection with something in each part that `disconnect` tells itself, and with a window and the front.
    #[test]
    fn a_connection_that_closes_leaves_nothing_behind() {
        let mut server = server();
        let client = new_client(&mut server, 30);
        let pid = Pid(30);
        let before = server.dock_place();
        let mut fx = Outgoing::default();

        let _ = send(&mut server, client, sender(30, 2), &GetEventShmem);
        assert!(server.memory.scoreboard(client).is_some());
        let id = server.structural_regions.reserve(client, 1).unwrap();
        let region = StructuralRegion {
            owner: client,
            wid: WindowId::NONE,
            parent: StructuralRegionId::NONE,
            layer_context: ContextId(0x9),
            kind: StructuralRegionType::Tracking,
            shape: Region::default(),
            event_mask: EventMask::empty(),
            clipped_by: WindowId::NONE,
            enabled: false,
        };
        assert_eq!(server.structural_regions.insert(id, region), Ok(()));
        let key = SpecialKey(1);
        let [own, others] = [1, 2].map(|low| ProcessSerialNumber { high: 0, low });
        let registered = server.hot_keys.register_special(key, own, client);
        assert_eq!(registered, Ok(()));
        assert!(server.claim_universal_owner(client));
        server.set_dock_place(client, DOCK_PLACE);
        assert_ne!(server.dock_place(), before);
        let space = server.create_connection_space(client, SpaceType::System, String::new());
        assert!(space.is_some());
        // An app hears once that the pointer is over its region.
        let position = server.pointer_position();
        let entered = |server: &mut WindowServer<_>| {
            let background = &mut server.background;
            background.set_shape(client, EventMask::MOUSE_ENTERED, None, position)
        };
        assert_eq!(entered(&mut server), Some(InputAction::Entered));
        assert_eq!(entered(&mut server), None);
        let bounds = DesktopRect::new(0, 0, 60, 24);
        let wid = server.create_window(client, pid, bounds, &mut fx).unwrap();
        server.activate(pid, &mut fx);
        assert_eq!(server.active_pid(), Some(pid));

        let _ = server.disconnect(client);
        assert_eq!(server.memory.scoreboard(client), None);
        assert_eq!(server.structural_regions().count(), 0);
        let used = server.structural_regions.use_id(client, id);
        assert_eq!(used, Err(IdError::NotReserved));
        let other = server.connect(None).unwrap();
        let registered = server.hot_keys.register_special(key, others, other);
        assert_eq!(registered, Ok(()));
        assert!(!server.is_universal_owner(client));
        assert_eq!(server.dock_place(), before);
        assert_eq!(server.spaces(SpaceMask::ALL), [SpaceId::USER]);
        assert_eq!(entered(&mut server), Some(InputAction::Entered));
        assert!(server.find_window(wid).is_none());
        assert_eq!(server.active_pid(), None);
        assert!(!server.is_connected(pid));
    }

    /// No request gets this far without a process: these two are only served on the port of a connection that has one.
    #[test]
    fn a_connection_without_a_process_leaves_no_universal_owner_or_dock_place() {
        let mut server = server();
        let [socket, other] = [(); 2].map(|()| server.connect(None).unwrap());
        let before = server.dock_place();
        assert!(server.claim_universal_owner(socket));
        server.set_dock_place(socket, DOCK_PLACE);
        assert_eq!(server.pid_of(socket), None);
        assert!(!server.claim_universal_owner(other));
        assert_ne!(server.dock_place(), before);

        let _ = server.disconnect(socket);
        assert_eq!(server.dock_place(), before);
        assert!(server.claim_universal_owner(other));
    }
}
