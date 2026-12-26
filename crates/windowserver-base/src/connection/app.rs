//! What a client has told the server about itself, kept on its connection.
//!
//! The interests decide which notifications a client is woken for. The masks and switches are stored and not used yet: they
//! will drive which events a client is sent.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use sugarplum_models::{PortHandle, ProcessSerialNumber, SymbolicHotKey};
use sugarplum_skylight_protocol::connection::{
    HotKeyId, HotKeyMode, ServiceRequestId, SetEventCapture, SetHotKey, SetSymbolicHotKeyWithOption,
};
use sugarplum_skylight_protocol::formats::plist::Plist;
use sugarplum_skylight_protocol::session::{
    GestureMask, NotifyKind, ProcessNotificationMask, SetNotifications, Word,
};

/// An application a client registered with `CreateApplication`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    /// The number it chose, which later calls name it by.
    pub psn: ProcessSerialNumber,
    /// Its name.
    pub name: String,
}

/// One client's connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppConnection {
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
    pub hot_keys: BTreeMap<SymbolicHotKey, SetSymbolicHotKeyWithOption>,
    /// `SetHotKey`: the hot keys the client asked for itself, by the number it gave each. No event is sent for one yet.
    pub own_hot_keys: BTreeMap<HotKeyId, SetHotKey>,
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
    pub properties: BTreeMap<String, Plist>,
    /// Show and hide requests other processes made of this one (`AppShowHideOp`), oldest first, until the client
    /// dequeues them.
    pub service_requests: VecDeque<ServiceRequest>,
    /// The records queued for the client's next `GetPortStreamOutofline`, and whether it was woken for them.
    pub(crate) events: crate::event_queue::EventQueue,
}

/// A show or hide request queued for an application.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServiceRequest {
    /// The request number the client completes it by.
    pub id: ServiceRequestId,
    /// The operation as the target gets it: 2 to hide and 3 to show. The numbers of `AppShowHideOp` that Big Sur never gives to
    /// a target are kept as they were sent.
    pub op: u32,
    /// The process that asked is not recorded; the target is the queue's owner.
    pub psn: ProcessSerialNumber,
}

impl AppConnection {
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
            hot_keys: BTreeMap::new(),
            own_hot_keys: BTreeMap::new(),
            hot_key_mode: HotKeyMode(0),
            event_capture: None,
            structural_ranges: Vec::new(),
            current_cursor: None,
            cursors: BTreeSet::new(),
            spinning: false,
            properties: BTreeMap::new(),
            service_requests: VecDeque::new(),
            events: crate::event_queue::EventQueue::new(),
        }
    }
}
