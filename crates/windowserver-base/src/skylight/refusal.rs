//! Why a request is refused. A handler gives the reason with the status that is all of the reply then, and
//! [`mach_request`](crate::WindowServer::mach_request) logs the one and sends the other.
//!
//! The status is not a property of the reason: Apple's server has different ones for the same cause in different routines.

use sugarplum_models::{
    DesktopPoint, OrderMode, PortKind, ReturnCode, SpaceId, SurfaceId, WindowId,
};
use sugarplum_skylight_protocol::fields::DisplayIdentifier;
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::request::Rejection;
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
    #[error("there is no display {0:?}")]
    NoDisplayNamed(DisplayIdentifier),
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

    /// Until every handler says why: the place that refuses the request logs it.
    #[error("no reason was given")]
    Unexplained,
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
            Self::WindowLimit { .. } => Some("window limit"),
            Self::BackingLimit { .. } => Some("backing limit"),
            Self::SurfaceLimit { .. } => Some("surface limit"),
            // `changeable_or_ignored` warns of the same kind.
            Self::SurfaceOfOtherWindow(_) => Some("surface of another window"),
            Self::SpaceCreate { .. } => Some("SpaceCreate refused"),
            _ => None,
        }
    }
}

/// Until every handler says why.
impl From<ReturnCode> for Refusal {
    fn from(code: ReturnCode) -> Self {
        Reason::Unexplained.with(code)
    }
}

/// Until every handler says why.
impl From<MigError> for Refusal {
    fn from(error: MigError) -> Self {
        Reason::Unexplained.with(error)
    }
}
