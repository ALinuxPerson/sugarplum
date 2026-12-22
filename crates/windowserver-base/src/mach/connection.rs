//! What a Mach client has told the server about itself, kept on its connection.
//!
//! The interests, masks and switches are stored and not used yet: they will drive which events a client is sent.

use sugarplum_mig::session::{GestureMask, NotifyKind, SetNotifications, Word};
use sugarplum_models::{PortHandle, ProcessSerialNumber, SymbolicHotKey};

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
    /// The option word and the kinds of `SetProcessNotifyInterests`, from its latest call.
    pub process_interests: (Word, Vec<NotifyKind>),
    /// The kinds of `SetConnectionNotifyInterests`, from its latest call.
    pub connection_interests: Vec<NotifyKind>,
    /// The word `SetNotifications` changes.
    pub notifications: Word,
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
    /// `SetSymbolicHotKeyWithOption`, by hot key id: kind, zero, hot key, option. A repeat for an id replaces it.
    pub hot_keys: std::collections::BTreeMap<SymbolicHotKey, [u32; 4]>,
    /// The structural region id ranges the connection reserved (`ReserveStructuralRegionIDRange`); its regions' ids lie in them.
    pub structural_ranges: Vec<std::ops::Range<sugarplum_models::StructuralRegionId>>,
    /// `SetRegisteredCursor`: the cursor the client made current.
    pub current_cursor: Option<String>,
    /// `SetConnectionProperty`: each value as the plist bytes the client sent.
    pub properties: std::collections::BTreeMap<String, Vec<u8>>,
    /// Show and hide requests other processes made of this one (`AppShowHideOp`), oldest first, until the client
    /// dequeues them.
    pub service_requests: std::collections::VecDeque<ServiceRequest>,
    /// `SetKeyTranslationTable`: the table as sent (5032 bytes in the recordings, at most [`crate::limits::MAX_KEY_TABLE_BYTES`]).
    pub key_table: Vec<u8>,
    /// The records queued for the client's next `GetPortStreamOutofline`, and whether it was woken for them.
    pub(crate) events: crate::events::EventQueue,
}

/// A structural region (a hit-test or tracking area) a client added to one of its windows. Stored for the events
/// increment; nothing routes events from them yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralRegion {
    /// The connection that added it.
    pub owner: sugarplum_models::ConnectionId,
    /// The window.
    pub wid: sugarplum_models::WindowId,
    /// The type word (1 in the samples).
    pub kind: u32,
    /// The shape in window coordinates.
    pub shape: sugarplum_mig::region::Region<sugarplum_models::WindowLocal>,
    /// `StructuralRegionSetEventMask`.
    pub event_mask: sugarplum_models::EventMask,
    /// `StructuralRegionSetClippedByWindow`: the window id, 0 for none.
    pub clipped_by: sugarplum_models::WindowId,
    /// `TrackingRegionSetIsEnabled`.
    pub enabled: bool,
}

/// A show or hide request queued for an application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceRequest {
    /// The request number the client completes it by.
    pub id: u32,
    /// The operation as the target gets it, which is not always the one `AppShowHideOp` sent (not decoded).
    pub op: u32,
    /// The process that asked is not recorded; the target is the queue's owner.
    pub psn: ProcessSerialNumber,
}

impl MachConnection {
    /// A connection that has said only what `NewConnectionPort` carries.
    #[must_use]
    pub const fn new(bundle: String, event_port: PortHandle) -> Self {
        Self {
            bundle,
            event_port,
            application: None,
            process_interests: (Word(0), Vec::new()),
            connection_interests: Vec::new(),
            notifications: SetNotifications::INITIAL,
            gesture_mask: GestureMask(0),
            window_modification: false,
            occlusion: false,
            coalesce_mask: 0,
            updates_disabled: 0,
            hot_keys: std::collections::BTreeMap::new(),
            structural_ranges: Vec::new(),
            current_cursor: None,
            properties: std::collections::BTreeMap::new(),
            service_requests: std::collections::VecDeque::new(),
            key_table: Vec::new(),
            events: crate::events::EventQueue::new(),
        }
    }
}
