//! What one client may make the server hold, in one place.
//!
//! A peer can send any number of well-formed requests, and the server keeps what they set; each limit below caps one kind
//! of state, and a request that would pass it is refused with `kCGErrorFailure` (1000) and changes nothing. A limit is at
//! least ten times the largest value in the four recordings of Big Sur's own clients (`goal27-mig-paired`, `-2`, `-3`
//! and `-nohost`); the observed maximum is stated with each, and `cargo test -p sugarplum-skylight-protocol --test
//! recordings -- --nocapture` with `SUGARPLUM_HARNESS_MIG_RECORDINGS` set prints it again (the "observed maxima" lines).
//! They are the server's own choice, not Apple's: Big Sur's stubs bound only a request's size (`config/skylight-mig/20G1443.tsv`).

/// Windows one connection may hold (`CreateWindow`). Not measured, so it may be less than ten times what a client of Apple's
/// makes; Calculator makes 7.
pub const MAX_WINDOWS_PER_CONNECTION: usize = 64;
/// Properties on one window (`SetWindowProperty`, by key). Observed: 3.
pub const MAX_PROPERTIES_PER_WINDOW: usize = 256;
/// Properties on all of one connection's windows together. Observed: 12.
pub const MAX_PROPERTIES_PER_CONNECTION: usize = 2048;
/// The bytes of one property value, as a plist or text, and so of a window's title. Observed: 63.
pub const MAX_PROPERTY_BYTES: usize = 4096;
/// Connection properties (`SetConnectionProperty`) on one connection. Observed: 2.
pub const MAX_CONNECTION_PROPERTIES: usize = 64;
/// The bytes of one connection property's plist. Observed: 42.
pub const MAX_CONNECTION_PROPERTY_BYTES: usize = 4096;
/// Named regions on one window (`SetWindowRegionInline`). Observed: 3.
pub const MAX_NAMED_REGIONS_PER_WINDOW: usize = 64;
/// Spaces that one connection has made and not destroyed (`SpaceCreate`). Observed: 3 (`goal27-mig-dock`).
pub const MAX_SPACES_PER_CONNECTION: usize = 64;
/// Surfaces of one window (`AddSurface`). Observed: 1 (`goal27-mig-dock`).
pub const MAX_SURFACES_PER_WINDOW: usize = 64;
/// Cursor names registered for the session (`RegisterCursorImages`), which outlive the connection. Observed: 1.
pub const MAX_SESSION_CURSORS: usize = 256;
/// Cursor names one connection has registered for itself. Observed: 0.
pub const MAX_CURSORS_PER_CONNECTION: usize = 256;
/// How often one connection may take the keys without releasing them (`StealKeyFocusReturningID`). Observed: 1.
pub const MAX_KEY_FOCUS_PER_CONNECTION: usize = 64;
/// Structural regions one connection may hold. Observed: 246.
pub const MAX_STRUCTURAL_REGIONS_PER_CONNECTION: usize = 4096;
/// Structural region ids one connection may reserve in all (`ReserveStructuralRegionIDRange`; one request asked for
/// 1000 in the recordings).
pub const MAX_RESERVED_STRUCTURAL_IDS: u64 = 16_384;
/// The bytes of one shape, shadow-properties plist or corner mask (encoded region bytes or plist bytes). Observed: 68
/// (shapes), 1140 (shadow properties), 1452 (corner mask).
pub const MAX_BLOB_BYTES: usize = 65_536;
/// The bytes of the session's key translation table (`SetKeyTranslationTable`). Observed: 5032; the largest layout of
/// macOS 27.2 is 18916.
pub const MAX_KEY_TABLE_BYTES: usize = 65_536;
/// Symbolic hot keys one connection sets, one per hot key id. Observed: 3.
pub const MAX_HOT_KEYS_PER_CONNECTION: usize = 256;
/// Hot keys of its own one connection has set (`SetHotKey`). Observed: 2, in Calculator while a menu is open
/// (`goal27-mig-menu3`).
pub const MAX_OWN_HOT_KEYS_PER_CONNECTION: usize = 256;
/// Show and hide requests waiting for one application to dequeue them. Observed: 2 for one target in a recording.
pub const MAX_SERVICE_REQUESTS_PER_TARGET: usize = 256;
/// Operations of one transaction that are carried out (`TransactionCommitAsync`); the later ones are dropped.
pub const MAX_OPERATIONS: usize = 4096;
/// Records queued for one Mach client's event stream before the oldest are dropped. The recordings never hold more than
/// 12 in one reply.
pub const MAX_QUEUED_EVENTS: usize = 256;
/// The encoded bytes queued for one Mach client's event stream (a record is 300 to 400 bytes). Observed: 1720 in one reply.
pub const MAX_QUEUED_EVENT_BYTES: usize = 64 * 1024;
/// The bytes of one window's pixel object (`GetWindowBackingPort`), and so the most one read of it returns: the protocol's
/// payload limit. Observed: 122880.
pub const MAX_BACKING_BYTES_PER_WINDOW: usize = sugarplum_ipc::mach::MAX_PAYLOAD_LEN;
/// The bytes of all of one connection's pixel objects, each of which the server keeps a copy of. Observed: 737280 (6
/// windows).
pub const MAX_BACKING_BYTES_PER_CONNECTION: usize = 64 * 1024 * 1024;
/// Reads of flushed rows one connection may have outstanding; rows flushed past it wait, one range for each window. Ours:
/// Apple's server reads nothing.
pub const MAX_BACKING_READS_PER_CONNECTION: usize = 8;
/// Color spaces registered in the session (`RegisterColorSpace`), besides the recorded ones. Observed: 1.
pub const MAX_COLOR_SPACES: usize = 64;
/// The bytes of all registered color spaces together. Observed: 3834.
pub const MAX_COLOR_SPACE_BYTES: usize = 1024 * 1024;
/// The bytes one `GetPortStreamOutofline` reply carries (about 45 records; the largest recorded reply is 1720); what is left stays queued and wakes the client again.
pub const MAX_STREAM_REPLY_BYTES: usize = 16 * 1024;
