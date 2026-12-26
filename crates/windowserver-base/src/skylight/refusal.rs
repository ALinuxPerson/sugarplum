//! Why a request is refused. A handler gives the reason with the status that is all of the reply then, and
//! [`mach_request`](crate::WindowServer::mach_request) logs the one and sends the other.
//!
//! The status is not a property of the reason: Apple's server has different ones for the same cause in different routines.

use sugarplum_models::{
    ColorSpaceId, ConnectionId, DesktopPoint, DisplayId, KeyFocusId, OrderMode, Pid, PortKind,
    ProcessSerialNumber, ReturnCode, SpaceId, StructuralRegionId, StructuralRegionType, SurfaceId,
    SymbolicHotKey, WindowId,
};
use sugarplum_skylight_protocol::connection::{HotKeyId, SpecialKey};
use sugarplum_skylight_protocol::displays::display_state::DisplayUnit;
use sugarplum_skylight_protocol::fields::DisplayIdentifier;
use sugarplum_skylight_protocol::request::Rejection;
use sugarplum_skylight_protocol::session::NotifyKind;
use sugarplum_skylight_protocol::spaces::{NewSpaceType, SpaceCreateOptions};
use sugarplum_skylight_protocol::window::WindowRight;

/// A refused request: what the client is told, and what the log says.
#[derive(Debug)]
pub(super) struct Refusal {
    pub code: ReturnCode,
    pub reason: Reason,
}

/// What is wrong with a request, with the values that show it. The log line has the routine, the sender and the status.
#[derive(Debug, thiserror::Error)]
pub(super) enum Reason {
    // Requests that reach no handler.
    #[error("there is no routine with this id on the {0:?} port")]
    NoRoutine(PortKind),
    #[error("{0}")]
    Rejected(Rejection),
    #[error("the connection port is not bound to this process")]
    UnboundPort,
    /// It has log lines of its own.
    #[error("the routine is not written yet")]
    Unhandled,

    // The sender, and other connections and processes.
    #[error("the sender has no connection")]
    NotConnected,
    #[error("a connection for {bundle:?} without a pid")]
    NoSenderPid { bundle: String },
    #[error("a connection for {bundle:?} on a socket that has one")]
    SocketInUse { bundle: String },
    #[error("there is no connection {0}")]
    NoConnection(ConnectionId),
    #[error("connection {0} is not the sender's")]
    OtherConnection(ConnectionId),
    #[error("connection {cid} is part of another process than {psn}")]
    ConnectionOfOtherProcess {
        cid: ConnectionId,
        psn: ProcessSerialNumber,
    },
    #[error("the sender has registered no application")]
    NoApplication,
    #[error("there is no process {0}")]
    NoProcess(ProcessSerialNumber),
    #[error("process {0} is not the sender's")]
    OtherProcess(ProcessSerialNumber),
    #[error("there is no process {0} to bring to the front")]
    NoFrontProcess(ProcessSerialNumber),
    #[error("an application {psn} for pid {pid}, which is not the sender's")]
    ApplicationOfOtherPid { pid: Pid, psn: ProcessSerialNumber },
    #[error("an application with the reserved number {0}")]
    ReservedProcess(ProcessSerialNumber),
    #[error("an application {0}, which is registered already")]
    TakenProcess(ProcessSerialNumber),
    #[error("another connection is the universal owner")]
    UniversalOwnerTaken,
    #[error("a broadcast of kind {} from a connection that is not the universal owner", .0.0)]
    NotUniversalOwner(NotifyKind),
    #[error("a broadcast of kind {}, which is not for clients", .0.0)]
    NotABroadcast(NotifyKind),

    // Limits.
    #[error("over the limit of {0}")]
    Limit(&'static str),
    #[error("over the limit of {limit} for window {wid}")]
    WindowLimit { wid: WindowId, limit: &'static str },
    #[error(
        "over a limit: {bytes} bytes for the backing of window {wid}, and {held} for the connection's others"
    )]
    BackingLimit {
        wid: WindowId,
        bytes: u64,
        held: u64,
    },
    #[error("over the limit of surfaces: window {wid} has {held}")]
    SurfaceLimit { wid: WindowId, held: usize },
    #[error("over the limit of cursors")]
    CursorLimit,
    #[error("over the limit of times a connection can take the keys")]
    KeyFocusLimit,
    #[error("over the limit of show and hide requests that wait for process {psn}: operation {op}")]
    ShowHideLimit { op: u32, psn: ProcessSerialNumber },
    #[error("over the limit of color spaces, with one of {bytes} bytes")]
    ColorSpaceLimit { bytes: usize },

    // Windows and surfaces.
    #[error("there is no window {0}")]
    NoWindow(WindowId),
    #[error("window {0} is not the sender's")]
    OtherWindow(WindowId),
    #[error("none of the {0} windows is the sender's")]
    OtherWindows(usize),
    #[error("a surface of window {0}, which is not the sender's")]
    SurfaceOfOtherWindow(WindowId),
    #[error("window {0} has no size")]
    EmptyWindow(WindowId),
    #[error("the shape of window {0} does not fit in desktop points")]
    ShapeOffDesktop(WindowId),
    #[error("there is no window at {0:?}")]
    NoWindowAt(DesktopPoint),
    #[error("there is no order mode {}", i32::from(*.0))]
    NoOrderMode(OrderMode),
    #[error("there is no right {} to a window", .0.0)]
    NoWindowRight(WindowRight),
    #[error("window {0} is no status item")]
    NoStatusItem(WindowId),
    #[error("window {wid} has no surface {surface}")]
    NoSurface { wid: WindowId, surface: SurfaceId },
    #[error("a surface cannot show content of kind {0}")]
    SurfaceContent(u32),

    // Displays and Spaces.
    #[error("there is no display {0}")]
    NoDisplay(DisplayId),
    #[error("there is no display {0:?}")]
    NoDisplayNamed(DisplayIdentifier),
    #[error("display {display} has no unit {}", .unit.0)]
    NoDisplayUnit {
        display: DisplayId,
        unit: DisplayUnit,
    },
    #[error("display {0} has no mode")]
    NoDisplayMode(DisplayId),
    #[error("there is no Space {0}")]
    NoSpace(SpaceId),
    #[error("none of the {0} Spaces exists")]
    NoSpaces(usize),
    #[error(
        "over a limit, or a kind of Space this server does not make: {kind:?} with {options:?} for a connection that has made {held}"
    )]
    SpaceCreate {
        kind: NewSpaceType,
        options: SpaceCreateOptions,
        held: usize,
    },

    // Keys and events.
    #[error("there is no symbolic hot key {0}")]
    NoSymbolicHotKey(SymbolicHotKey),
    #[error("this server has no default for symbolic hot key {0}")]
    HotKeyWithoutDefault(SymbolicHotKey),
    #[error("symbolic hot key {0} is not pressed with a key")]
    HotKeyWithoutKey(SymbolicHotKey),
    #[error("the connection has no hot key {}", .0.0)]
    NoHotKey(HotKeyId),
    #[error("hot key {} has modifiers that no hot key can have", .0.0)]
    HotKeyModifiers(HotKeyId),
    #[error("there is no special key {}", .0.0)]
    NoSpecialKey(SpecialKey),
    #[error("process {psn} has not registered for special key {}", .key.0)]
    SpecialKeyNotHeld {
        key: SpecialKey,
        psn: ProcessSerialNumber,
    },
    #[error("process {holder} has registered for special key {}", .key.0)]
    SpecialKeyTaken {
        key: SpecialKey,
        holder: ProcessSerialNumber,
    },
    #[error("the sender is the front process and has the keys already")]
    HasKeyFocus,
    #[error("the sender has not taken the keys with id {0}")]
    NoKeyFocus(KeyFocusId),
    #[error("another connection has all events to itself")]
    EventsCaptured,
    #[error("there is no structural region {0}")]
    NoRegion(StructuralRegionId),
    #[error("structural region {0} is another process's")]
    OtherRegion(StructuralRegionId),
    #[error("structural region {id} for window {wid} is in no range the connection reserved")]
    UnreservedRegion {
        id: StructuralRegionId,
        wid: WindowId,
    },
    #[error("structural region {id} for window {wid}, whose id was used before")]
    UsedRegion {
        id: StructuralRegionId,
        wid: WindowId,
    },
    #[error("structural region {id} of type {}, which does not exist", u32::from(*.kind))]
    RegionType {
        id: StructuralRegionId,
        kind: StructuralRegionType,
    },
    #[error("structural region {0} in both a region and a layer context")]
    RegionInTwo(StructuralRegionId),
    #[error("structural region {id} in region {parent}, which is none of window {wid}")]
    RegionInNoRegion {
        id: StructuralRegionId,
        parent: StructuralRegionId,
        wid: WindowId,
    },
    #[error("structural region {id} in region {parent}, which is another process's")]
    RegionInOtherRegion {
        id: StructuralRegionId,
        parent: StructuralRegionId,
    },
    #[error("structural region {id} for window {wid}, which does not exist")]
    RegionOfNoWindow {
        id: StructuralRegionId,
        wid: WindowId,
    },
    #[error("structural region {id} for window {wid}, which is not the sender's")]
    RegionOfOtherWindow {
        id: StructuralRegionId,
        wid: WindowId,
    },
    #[error("structural region {0} has an empty shape")]
    EmptyRegion(StructuralRegionId),
    #[error("over the limit of shape bytes: structural region {id} has {bytes}")]
    RegionShape {
        id: StructuralRegionId,
        bytes: usize,
    },
    #[error("over the limit of structural regions: {id} for a connection that has {held}")]
    RegionLimit { id: StructuralRegionId, held: usize },
    #[error("a pressure configuration of {bytes} bytes that is not valid")]
    PressureConfiguration { bytes: usize },
    #[error("a reserved word is {0}, not 0")]
    ReservedWord(u64),

    // Color spaces.
    #[error("there is no color space {0}")]
    NoColorSpace(ColorSpaceId),
    #[error("a color space of {bytes} bytes is too long")]
    LongColorSpace { bytes: usize },
    #[error("a color space of {bytes} bytes is not a property list this server reads")]
    UnreadableColorSpace { bytes: usize },
}

/// Every connection has a number of handles for the memory the relay makes for it, and this one has used them all.
pub(super) const MEMORY_LIMIT: Reason = Reason::Limit("memory handles per connection");

/// The status an answer has, for a handler that logs it.
pub(super) fn status<T>(answer: &Result<T, Refusal>) -> ReturnCode {
    let refusal = answer.as_ref().err();
    refusal.map_or(ReturnCode::SUCCESS, |refusal| refusal.code)
}

impl Reason {
    /// Refuse the request with this status.
    pub fn with(self, code: impl Into<ReturnCode>) -> Refusal {
        Refusal {
            code: code.into(),
            reason: self,
        }
    }

    /// The kind of the warning that this is, or `None` if it is only logged at `debug`. Each kind is a warning once for a
    /// connection. So it is a fixed text, and nothing the client sends is part of it: that would let it fill the log.
    pub const fn warning(&self) -> Option<&'static str> {
        match self {
            Self::NoRoutine(_) => Some("unknown Mach message id"),
            Self::Rejected(_) => Some("refused a Mach request"),
            Self::UnboundPort => Some("connection port of another pid"),
            Self::NoSenderPid { .. } => Some("NewConnectionPort without a pid"),
            Self::SocketInUse { .. } => Some("NewConnectionPort on a bound socket"),
            Self::NoFrontProcess(_) => Some("SetFrontProcess for an unknown process"),
            Self::ApplicationOfOtherPid { .. }
            | Self::ReservedProcess(_)
            | Self::TakenProcess(_) => Some("CreateApplication refused"),
            Self::UniversalOwnerTaken => Some("second universal owner"),
            Self::NotUniversalOwner(_) | Self::NotABroadcast(_) => Some("broadcast refused"),
            Self::WindowLimit { .. } => Some("window limit"),
            Self::BackingLimit { .. } => Some("backing limit"),
            Self::SurfaceLimit { .. } => Some("surface limit"),
            Self::CursorLimit => Some("cursor limit"),
            Self::KeyFocusLimit => Some("key focus limit"),
            Self::ShowHideLimit { .. } => Some("show or hide request refused"),
            Self::UnreservedRegion { .. }
            | Self::UsedRegion { .. }
            | Self::RegionType { .. }
            | Self::RegionInTwo(_)
            | Self::RegionInNoRegion { .. }
            | Self::RegionInOtherRegion { .. }
            | Self::EmptyRegion(_)
            | Self::RegionOfNoWindow { .. }
            | Self::RegionOfOtherWindow { .. }
            | Self::RegionShape { .. }
            | Self::RegionLimit { .. } => Some("structural region refused"),
            Self::ColorSpaceLimit { .. } => Some("color space limit"),
            Self::LongColorSpace { .. } | Self::UnreadableColorSpace { .. } => {
                Some("color space refused")
            }
            // `changeable_or_ignored` warns of the same kind.
            Self::SurfaceOfOtherWindow(_) => Some("surface of another window"),
            Self::SpaceCreate { .. } => Some("SpaceCreate refused"),
            Self::HotKeyWithoutDefault(_) => Some("symbolic hot key without a default"),
            _ => None,
        }
    }
}
