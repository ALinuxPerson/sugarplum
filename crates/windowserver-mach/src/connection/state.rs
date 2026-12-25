//! What a Mach client has told the server about itself, kept on its connection.
//!
//! The interests decide which notifications a client is woken for. The masks and switches are stored and not used yet: they
//! will drive which events a client is sent.

use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::FxHashSet;
use sugarplum_mig::connection::{
    EventCaptureOptions, HotKeyId, HotKeyMode, ServiceRequestId, SetEventCapture, SetHotKey,
    SetSymbolicHotKeyWithOption,
};
use sugarplum_mig::formats::plist::Plist;
use sugarplum_mig::session::{
    GestureMask, NotifyKind, ProcessNotificationMask, SetNotifications, Word,
};
use sugarplum_models::{
    ConnectionId, MessageId, Pid, PortHandle, ProcessSerialNumber, SymbolicHotKey,
};

/// An application a client registered with `CreateApplication`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    /// The number it chose, which later calls name it by.
    pub psn: ProcessSerialNumber,
    /// Its name.
    pub name: String,
}

/// One Mach client's connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachConnection {
    /// Its bundle identifier.
    pub bundle: String,
    /// The relay's handle for the port it wants event wakeups on.
    pub event_port: PortHandle,
    /// The application it registered, if it has.
    pub application: Option<Application>,
    /// `SetAuxConn`: the application of another connection of the process, which this one belongs to.
    pub auxiliary_of: Option<ProcessSerialNumber>,
    /// The option word and the kinds of `SetProcessNotifyInterests`, from its latest call.
    pub process_interests: (Word, Vec<NotifyKind>),
    /// The kinds of `SetConnectionNotifyInterests`, from its latest call.
    pub connection_interests: Vec<NotifyKind>,
    /// The word `SetNotifications` changes.
    pub notifications: ProcessNotificationMask,
    /// The mask of `SetGestureEventSubmask`.
    pub gesture_mask: GestureMask,
    /// Whether the client asked for window modification notifications.
    pub window_modification: bool,
    /// Whether the client asked for occlusion notifications.
    pub occlusion: bool,
    /// `CoalesceEventsInMask`, as sent: which numbering its bits use is not understood.
    pub coalesce_mask: u32,
    /// `DisableUpdateForConnection` minus `ReenableUpdateForConnectionSync`: how many updates the client holds back.
    /// Nothing batches updates yet; the count is kept.
    pub updates_disabled: u32,
    /// `SetSymbolicHotKeyWithOption`: the latest request for each hot key id.
    pub hot_keys: std::collections::BTreeMap<SymbolicHotKey, SetSymbolicHotKeyWithOption>,
    /// `SetHotKey`: the hot keys the client asked for itself, by the number it gave each. No event is sent for one yet.
    pub own_hot_keys: std::collections::BTreeMap<HotKeyId, SetHotKey>,
    /// `SetGlobalHotKeyOperatingMode`: which hot keys are to work. Nothing goes by it yet.
    pub hot_key_mode: HotKeyMode,
    /// `SetEventCapture`: the events the connection wants, whatever window they are for. No event is routed by it yet.
    pub event_capture: Option<SetEventCapture>,
    /// The structural region id ranges the connection reserved (`ReserveStructuralRegionIDRange`); its regions' ids lie in them.
    pub structural_ranges: Vec<std::ops::Range<sugarplum_models::StructuralRegionId>>,
    /// The cursor the client made current, by `SetRegisteredCursor` or as it registered it, if that has a name.
    pub current_cursor: Option<String>,
    /// `RegisterCursorImages`: the names of the cursors that are for this connection alone.
    pub cursors: BTreeSet<String>,
    /// `ConnectionSetSpinning`: whether the app stopped responding. Big Sur shows the wait cursor over its windows then, which
    /// there is none of here.
    pub spinning: bool,
    /// `SetConnectionProperty`: each value as sent, by key.
    pub properties: std::collections::BTreeMap<String, Plist>,
    /// Show and hide requests other processes made of this one (`AppShowHideOp`), oldest first, until the client
    /// dequeues them.
    pub service_requests: std::collections::VecDeque<ServiceRequest>,
    /// The records queued for the client's next `GetPortStreamOutofline`, and whether it was woken for them.
    pub(crate) events: crate::events::EventQueue,
}

/// A show or hide request queued for an application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceRequest {
    /// The request number the client completes it by.
    pub id: ServiceRequestId,
    /// The operation as the target gets it, which is not always the one `AppShowHideOp` sent (not decoded).
    pub op: u32,
    /// The process that asked is not recorded; the target is the queue's owner.
    pub psn: ProcessSerialNumber,
}

impl MachConnection {
    /// The application the connection is part of: the one it registered or, for an auxiliary connection, the one that named
    /// it.
    #[must_use]
    pub fn psn(&self) -> Option<ProcessSerialNumber> {
        let own = self.application.as_ref().map(|app| app.psn);
        own.or(self.auxiliary_of)
    }

    /// A connection that has said only what `NewConnectionPort` carries.
    #[must_use]
    pub const fn new(bundle: String, event_port: PortHandle) -> Self {
        Self {
            bundle,
            event_port,
            application: None,
            auxiliary_of: None,
            process_interests: (Word(0), Vec::new()),
            connection_interests: Vec::new(),
            notifications: SetNotifications::INITIAL,
            gesture_mask: GestureMask(0),
            window_modification: false,
            occlusion: false,
            coalesce_mask: 0,
            updates_disabled: 0,
            hot_keys: std::collections::BTreeMap::new(),
            own_hot_keys: std::collections::BTreeMap::new(),
            hot_key_mode: HotKeyMode(0),
            event_capture: None,
            structural_ranges: Vec::new(),
            current_cursor: None,
            cursors: BTreeSet::new(),
            spinning: false,
            properties: std::collections::BTreeMap::new(),
            service_requests: std::collections::VecDeque::new(),
            events: crate::events::EventQueue::new(),
        }
    }
}

/// What is kept for one connection of either protocol.
#[derive(Default)]
struct Client {
    /// The process, once it has connected over Mach.
    pid: Option<Pid>,
    /// What a Mach client said about itself, once it has connected.
    mach: Option<MachConnection>,
    /// Message ids of unhandled Mach routines already logged for this client.
    unhandled: FxHashSet<MessageId>,
    /// The kinds of peer-triggered warning already logged for this client.
    warned: FxHashSet<&'static str>,
}

/// The open connections. Only those that connected over Mach (`NewConnectionPort`) have a [`MachConnection`].
#[derive(Default)]
pub(crate) struct Clients {
    /// In connection order, which is ID order.
    clients: BTreeMap<ConnectionId, Client>,
}

impl Clients {
    /// Add a connection.
    pub fn add(&mut self, id: ConnectionId) {
        self.clients.insert(id, Client::default());
    }

    /// Forget a connection that closed.
    pub fn remove(&mut self, id: ConnectionId) {
        self.clients.remove(&id);
    }

    /// Whether a connection is open.
    pub fn contains(&self, id: ConnectionId) -> bool {
        self.clients.contains_key(&id)
    }

    /// Keep what a Mach client of process `pid` named when it connected.
    pub fn set_mach(&mut self, id: ConnectionId, pid: Pid, bundle: String, event_port: PortHandle) {
        if let Some(client) = self.clients.get_mut(&id) {
            client.pid = Some(pid);
            client.mach = Some(MachConnection::new(bundle, event_port));
        }
    }

    /// A Mach client's connection record.
    pub fn mach(&self, id: ConnectionId) -> Option<&MachConnection> {
        self.clients.get(&id)?.mach.as_ref()
    }

    /// The process serial number of the application a process registered over Mach.
    pub fn psn_of(&self, pid: Pid) -> Option<ProcessSerialNumber> {
        self.clients.values().find_map(|client| {
            let app = client.mach.as_ref()?.application.as_ref()?;
            (client.pid == Some(pid)).then_some(app.psn)
        })
    }

    /// A Mach client's connection record, to change.
    pub fn mach_mut(&mut self, id: ConnectionId) -> Option<&mut MachConnection> {
        self.clients.get_mut(&id)?.mach.as_mut()
    }

    /// Every Mach client with its process, in connection order.
    pub fn mach_clients(&self) -> impl Iterator<Item = (ConnectionId, Pid)> {
        self.clients
            .iter()
            .filter(|(_, client)| client.mach.is_some())
            .filter_map(|(&id, client)| Some((id, client.pid?)))
    }

    /// Whether a connection of process `pid` is to be woken for a notification of a kind: it named the kind itself, a
    /// connection of the process did so for all of them, or neither ever named any.
    pub fn wakes_for(&self, id: ConnectionId, pid: Pid, kind: NotifyKind) -> bool {
        let own = self.mach(id).map(|mach| &mach.connection_interests);
        let of_process = self
            .clients
            .values()
            .filter(|client| client.pid == Some(pid))
            .filter_map(|client| Some(&client.mach.as_ref()?.process_interests.1));
        let mut named = false;
        for interests in own.into_iter().chain(of_process) {
            if interests.contains(&kind) {
                return true;
            }
            named |= !interests.is_empty();
        }
        !named
    }

    /// The connection and application registered under a process serial number.
    pub fn application(&self, psn: ProcessSerialNumber) -> Option<(ConnectionId, Pid)> {
        self.clients.iter().find_map(|(&id, client)| {
            let app = client.mach.as_ref()?.application.as_ref()?;
            (app.psn == psn).then_some((id, client.pid?))
        })
    }

    /// Whether a connection other than `client` captures events and lets nobody else do so.
    pub fn events_are_captured_from(&self, client: ConnectionId) -> bool {
        self.clients
            .iter()
            .filter(|&(&id, _)| id != client)
            .filter_map(|(_, client)| client.mach.as_ref()?.event_capture)
            .any(|capture| capture.options.contains(EventCaptureOptions::EXCLUSIVE))
    }

    /// The bundle identifier a Mach client named.
    pub fn bundle_of(&self, id: ConnectionId) -> Option<&str> {
        self.clients
            .get(&id)?
            .mach
            .as_ref()
            .map(|mach| mach.bundle.as_str())
    }

    /// The relay handle of the port a Mach client wants event wakeups on.
    pub fn event_port_of(&self, id: ConnectionId) -> Option<PortHandle> {
        self.clients
            .get(&id)?
            .mach
            .as_ref()
            .map(|mach| mach.event_port)
    }

    /// `true` the first time a connection calls an unhandled Mach routine.
    pub fn first_unhandled(&mut self, id: ConnectionId, msgh_id: MessageId) -> bool {
        self.clients
            .get_mut(&id)
            .is_none_or(|client| client.unhandled.insert(msgh_id))
    }

    /// `true` the first time a connection triggers a warning of this kind, so a peer cannot fill the log by repeating it.
    pub fn first_warning(&mut self, id: ConnectionId, kind: &'static str) -> bool {
        self.clients
            .get_mut(&id)
            .is_none_or(|client| client.warned.insert(kind))
    }

    /// Whether a process has a connection that connected over Mach (`NewConnectionPort`).
    pub fn has_mach_connection(&self, pid: Pid) -> bool {
        self.clients
            .values()
            .any(|client| client.pid == Some(pid) && client.mach.is_some())
    }

    /// Whether `id` is a connection that connected over Mach.
    pub fn is_mach(&self, id: ConnectionId) -> bool {
        self.clients
            .get(&id)
            .is_some_and(|client| client.mach.is_some())
    }
}
