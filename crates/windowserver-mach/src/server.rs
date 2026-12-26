//! The server as Apple's SkyLight clients see it: the session's state machine, and around it what only they use.

use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::{FxHashMap, FxHashSet};
use sugarplum_keyboard::KeyTranslation;
use sugarplum_mig::connection::{ServiceRequestId, SessionUser};
use sugarplum_mig::transaction::Opcode;
use sugarplum_models::{
    ConnectionId, DesktopPoint, HostTime, Pid, PortHandle, ScreenshotError, Seq,
    StructuralRegionId, SymbolicHotKey,
};
use sugarplum_protocol::{ClientMessage, Header, ServerMessage};
use sugarplum_windowserver_base::{
    Backings, Config, Effects, Event, Input, WindowKey, WindowListRequest, WindowServer,
};

use crate::connection::{Clients, ColorSpaces, MachConnection, StructuralRegion};
use crate::front_report::FrontReports;
use crate::memory::Memory;
use crate::session::{DisplayDescription, SessionState};
use crate::window::{MachWindow, WindowState};
use crate::{Delivery, Outgoing, socket};

/// The session's state machine for clients of both protocols: a [`WindowServer`], which knows the windows and speaks the
/// socket protocol, and the state only Apple's SkyLight clients have, who speak Mach through the relay.
///
/// Every call that changes the session goes through this type, because what it leads to is turned into messages and records
/// for the clients here. [`MachWindowServer::server`] is for reading.
pub struct MachWindowServer<B> {
    pub(crate) server: WindowServer<B>,
    /// The user the compositor runs as, which the session dictionary names (`CopySessionClientDictionary`). This crate does
    /// no I/O: the compositor looks it up.
    pub(crate) session_user: SessionUser,
    /// What is kept for each connection.
    pub(crate) clients: Clients,
    /// What is kept for each window that a Mach request made or changed.
    pub(crate) windows: FxHashMap<WindowKey, WindowState>,
    /// What keys type in the Mach clients' events.
    pub(crate) key_translation: KeyTranslation,
    pub(crate) memory: Memory,
    /// The color spaces clients registered, for the whole session.
    pub(crate) color_spaces: ColorSpaces,
    /// The opcodes of transaction operations that were met and are not read, each logged once.
    pub(crate) unread_opcodes: FxHashSet<Opcode>,
    /// The display configuration clients were last told of, with the seeds they send back.
    pub(crate) display_description: DisplayDescription,
    /// What the session's special clients have said about it.
    pub(crate) session: SessionState,
    /// The next number for a show or hide request queued for an application.
    pub(crate) next_service_request: ServiceRequestId,
    /// Connections that present buffers for their process's windows, and the process (`ClientMessage::Present`).
    pub(crate) presenters: FxHashMap<ConnectionId, Pid>,
    /// The structural regions clients added, by id, and the next id to hand out.
    pub(crate) structural: BTreeMap<StructuralRegionId, StructuralRegion>,
    pub(crate) next_structural_id: StructuralRegionId,
    /// The symbolic hot keys that a client turned off, for the whole session. Nothing here presses one yet.
    pub(crate) disabled_hot_keys: BTreeSet<SymbolicHotKey>,
    /// The latest time the caller gave the server: the timestamp of events that no input
    /// stamped, such as an app's activation.
    pub(crate) clock: HostTime,
    /// What LaunchServices is told about the front app, through the relay.
    pub(crate) front_reports: FrontReports,
}

impl<B: Backings> MachWindowServer<B> {
    /// An empty session of the user `session_user`.
    pub fn new(config: Config, session_user: SessionUser, backings: B) -> Self {
        let server = WindowServer::new(config, backings);
        let display_description = DisplayDescription::new(server.display());
        Self {
            server,
            session_user,
            clients: Clients::default(),
            windows: FxHashMap::default(),
            key_translation: KeyTranslation::default(),
            memory: Memory::default(),
            color_spaces: ColorSpaces::default(),
            unread_opcodes: FxHashSet::default(),
            display_description,
            session: SessionState::default(),
            next_service_request: ServiceRequestId(1),
            presenters: FxHashMap::default(),
            structural: BTreeMap::new(),
            next_structural_id: StructuralRegionId(1),
            disabled_hot_keys: BTreeSet::new(),
            clock: HostTime::default(),
            front_reports: FrontReports::default(),
        }
    }

    /// The session's windows and everything else both protocols share, to read.
    pub const fn server(&self) -> &WindowServer<B> {
        &self.server
    }

    /// Add a client socket. `None` once connection IDs run out.
    pub fn connect(&mut self) -> Option<ConnectionId> {
        let client = self.server.connect()?;
        self.clients.add(client);
        Some(client)
    }

    /// Bind a client to the process named in its first frame, as [`WindowServer::identify`] does.
    pub fn identify(&mut self, client: ConnectionId, pid: Pid) -> bool {
        self.server.identify(client, pid)
    }

    /// Handle one message from a client. `payload` holds the bytes that followed
    /// its frame.
    pub fn handle(
        &mut self,
        client: ConnectionId,
        header: Header,
        message: ClientMessage,
        payload: &[u8],
    ) -> Outgoing {
        if let ClientMessage::Present = message {
            return self.attach_presenter(client, header);
        }
        if let Some(&presenting) = self.presenters.get(&client) {
            return self.presenter_message(client, presenting, header, message);
        }
        if let ClientMessage::MachMemoryData { ok, .. } = message {
            // The relay answers a memory read; it names no process.
            return self.memory_data(client, header.seq, ok, payload);
        }
        if let ClientMessage::MachFrontAppReported { outcome } = message {
            // As the relay's: it names no process.
            return self.front_app_reported(client, header.seq, outcome);
        }
        if let ClientMessage::MachRequest { port, msgh_id, .. } = message {
            // A Mach request carries its sender's pid in its header. The relay's control socket carries requests of many
            // processes and has no pid of its own; a connection socket has the pid its `NewConnectionPort` named. So a
            // Mach request is checked against the socket's pid (if it has one) in `mach_request`, and binds none.
            return self.mach_request(client, header, port, msgh_id, payload);
        }
        // Every other message is the socket protocol's.
        let mut fx = Outgoing::default();
        self.change(&mut fx, |server, effects| {
            *effects = server.handle(client, header, message, payload);
        });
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
        let mach = self.clients.is_mach(client);
        self.clients.remove(client);
        let mut presenter = None;
        if let Some(pid) = self.server.pid_of(client) {
            // The windows of a Mach connection are told to the process's presenter, which is still there at this point: it
            // goes with the process's last Mach connection, just below.
            presenter = self.presenter_of(pid).filter(|_| mach);
            // The presenter of a process goes with its last Mach connection.
            if !self.clients.has_mach_connection(pid) {
                self.presenters.retain(|_, presenting| *presenting != pid);
            }
        }
        // The windows' memory objects go with their connection's socket, so the relay is not told to destroy them.
        let released = |_: &mut Self, _, (pid, wid), _, fx: &mut Outgoing| {
            if let Some(presenter) = presenter {
                fx.send(presenter, pid, ServerMessage::WindowGone { wid });
            }
        };
        self.change_with(&mut fx, released, |server, effects| {
            *effects = server.disconnect(client);
        });
        fx
    }

    /// Route input that happened at `timestamp`.
    pub fn input(&mut self, input: Input, timestamp: HostTime) -> Outgoing {
        self.clock = self.clock.max(timestamp);
        let mut fx = Outgoing::default();
        self.change(&mut fx, |server, effects| {
            *effects = server.input(input, timestamp);
        });
        self.write_cursor_location(&mut fx);
        fx
    }

    /// Answer a screenshot request.
    pub fn complete_screenshot(
        &mut self,
        pid: Pid,
        seq: Seq,
        result: Result<(), ScreenshotError>,
        size: (u32, u32),
    ) -> Outgoing {
        let mut fx = Outgoing::default();
        self.change(&mut fx, |server, effects| {
            *effects = server.complete_screenshot(pid, seq, result, size);
        });
        fx
    }

    /// Answer a window list request.
    pub fn complete_window_list(
        &mut self,
        request: &WindowListRequest,
        result: Result<(), ScreenshotError>,
    ) -> Outgoing {
        let mut fx = Outgoing::default();
        self.change(&mut fx, |server, effects| {
            *effects = server.complete_window_list(request, result);
        });
        fx
    }

    /// Move the fades to `now`, as [`WindowServer::tick`] does. Returns whether anything changed.
    pub fn tick(&mut self, now: HostTime) -> bool {
        self.clock = self.clock.max(now);
        self.server.tick(now)
    }

    /// Record that a window's latest frame reached the renderer. A window is
    /// not visible before its first one.
    pub fn mark_presented(&mut self, key: WindowKey) {
        self.server.mark_presented(key);
    }

    /// Put the pointer somewhere without sending anything, to start with.
    pub fn place_pointer(&mut self, position: DesktopPoint) {
        self.server.place_pointer(position);
    }

    /// The bundle identifier a Mach client named when it connected.
    pub fn bundle_of(&self, client: ConnectionId) -> Option<&str> {
        self.clients.bundle_of(client)
    }

    /// The relay handle of the port a Mach client wants its event wakeups on.
    pub fn event_port_of(&self, client: ConnectionId) -> Option<PortHandle> {
        self.clients.event_port_of(client)
    }

    /// What a Mach client has told the server and made it hold, or `None` for a connection that did not connect over Mach.
    pub fn mach_connection(&self, client: ConnectionId) -> Option<&MachConnection> {
        self.clients.mach(client)
    }

    /// What only Apple's SkyLight sets on a window, or `None` for one that no Mach request made or changed.
    pub fn mach_window(&self, key: WindowKey) -> Option<&MachWindow> {
        self.windows.get(&key).map(|state| &state.attributes)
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

    /// Change the session: call the inner server, then act on what that led to, event by event. Every call that has events
    /// goes through here, as this makes the [`Effects`] such a call needs, so that a client has what follows from its request
    /// by the time it is answered.
    pub(crate) fn change<R>(
        &mut self,
        fx: &mut Outgoing,
        call: impl FnOnce(&mut WindowServer<B>, &mut Effects) -> R,
    ) -> R {
        self.change_with(fx, Self::window_released, call)
    }

    /// [`Self::change`], with what to do for a window that is gone: `released` gets what was kept for it, its key and its
    /// owner.
    fn change_with<R>(
        &mut self,
        fx: &mut Outgoing,
        mut released: impl FnMut(&mut Self, Option<WindowState>, WindowKey, ConnectionId, &mut Outgoing),
        call: impl FnOnce(&mut WindowServer<B>, &mut Effects) -> R,
    ) -> R {
        let mut effects = Effects::default();
        let result = call(&mut self.server, &mut effects);
        let Effects {
            mut events,
            redraw,
            moved,
            hotkey,
        } = effects;
        fx.redraw |= redraw;
        fx.moved |= moved;
        fx.hotkey = hotkey.or(fx.hotkey);
        // Big Sur tells of every item a call shows or hides before it tells where any of them is.
        events.sort_by_key(|event| !matches!(event, Event::StatusItemShown { .. }));
        for event in events {
            match event {
                Event::Input { to, pid, event } if self.clients.is_mach(to) => {
                    self.queue_input(to, pid, &event, &mut fx.deliveries);
                }
                Event::Input { to, pid, event } => socket::send_input(fx, to, pid, &event),
                Event::AppActivation { to, pid, active } if self.clients.is_mach(to) => {
                    self.queue_activation(to, pid, active, &mut fx.deliveries);
                }
                Event::AppActivation { to, pid, active } => {
                    socket::send_activation(fx, to, pid, active);
                }
                Event::StatusItemShown { key, owner, shown } => {
                    self.status_item_shown(key, owner, shown, fx);
                }
                Event::StatusItemPlaced { key, owner, rect } if self.clients.is_mach(owner) => {
                    self.queue_window_moved(key, owner, rect, &mut fx.deliveries);
                }
                Event::StatusItemPlaced { key, owner, rect } => {
                    socket::send_status_frame(fx, owner, key, rect);
                }
                Event::KeyFocus(notice) => self.key_focus_changed(notice, fx),
                Event::WindowResized { key, size } => self.client_backing_resized(key, size, fx),
                Event::WindowReleased { key, owner } => {
                    let state = self.windows.remove(&key);
                    released(self, state, key, owner, fx);
                }
                Event::ProcessLeft(pid) => self.drop_pages(pid, fx),
                Event::Message {
                    to,
                    pid,
                    message,
                    payload,
                } => fx.deliveries.push(Delivery {
                    to,
                    pid,
                    message,
                    payload,
                }),
                Event::Screenshot(request) => fx.screenshots.push(request),
                Event::WindowList(request) => fx.window_lists.push(request),
            }
        }
        result
    }

    /// A window's client released it: its memory objects and structural regions go, and its presenter is told.
    fn window_released(
        &mut self,
        state: Option<WindowState>,
        key: WindowKey,
        owner: ConnectionId,
        fx: &mut Outgoing,
    ) {
        let (pid, wid) = key;
        if let Some(state) = state {
            if let Some(page) = state.state_page {
                self.memory_destroy(owner, page, fx);
            }
            self.release_client_backing(key, owner, &state.backing, fx);
        }
        // Only a window of a Mach connection has a presenter: a socket-path app's pixels never go through one.
        if self.clients.is_mach(owner)
            && let Some(presenter) = self.presenter_of(pid)
        {
            fx.send(presenter, pid, ServerMessage::WindowGone { wid });
        }
        // The window's structural regions go with it.
        self.structural.retain(|_, region| region.wid != wid);
    }

    /// What is kept for a window, made if it is the first of it. `None` for a window that does not exist.
    pub(crate) fn window_state(&mut self, key: WindowKey) -> Option<&mut WindowState> {
        let owner = self.server.window(key)?.owner();
        Some(
            self.windows
                .entry(key)
                .or_insert_with(|| WindowState::new(owner)),
        )
    }
}
