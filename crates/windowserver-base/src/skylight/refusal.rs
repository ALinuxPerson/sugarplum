//! Why a request is refused. A handler gives the reason with the status that is all of the reply then, and
//! [`mach_request`](crate::WindowServer::mach_request) logs the one and sends the other.
//!
//! The status is not a property of the reason: Apple's server has different ones for the same cause in different routines.

use sugarplum_models::{PortKind, ReturnCode};
use sugarplum_skylight_protocol::request::Rejection;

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

    /// Until every handler says why: the place that refuses the request logs it.
    #[error("no reason was given")]
    Unexplained,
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
