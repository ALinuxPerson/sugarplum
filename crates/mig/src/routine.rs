//! The server's routine table and the checks every MIG stub makes before it runs.

use sugarplum_models::{MessageId, PortKind};

use crate::message::{Message, MigError};
use crate::table;

/// A MIG subsystem WindowServer serves. The two callback subsystems, whose routines WindowServer calls
/// in a client, are not here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subsystem {
    /// `CGXRendezvous`, ids 29000 to 29034: sessions.
    Rendezvous,
    /// `CGXServices`, ids 29200 to 29733: the per-connection routines.
    Services,
    /// `CGXWindowServer`, ids 29800 to 29863: new connections, event taps, shared-memory lookups.
    WindowServer,
    /// `WSXServicesRelocated`, ids 30000 to 30028: more per-connection routines.
    ServicesRelocated,
    /// `WSXServerRelocated`, ids 32000 to 32007: more session routines.
    ServerRelocated,
}

/// The request size a stub accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestSize {
    /// Exactly this many bytes.
    Fixed(u32),
    /// At least this many: an inline array or string follows.
    AtLeast(u32),
    /// The generator did not decode the stub's check.
    Unknown,
}

/// One routine of the server's message table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Routine {
    /// The subsystem it belongs to.
    pub subsystem: Subsystem,
    /// Its request message id; the reply's is 100 more.
    pub id: MessageId,
    /// The routine's name, as in the stub `_X<name>`.
    pub name: &'static str,
    /// The request sizes the stub accepts, without the trailer.
    pub size: RequestSize,
    /// Whether the stub accepts only a complex message (`Some(true)`), or only a simple one.
    pub complex: Option<bool>,
}

impl Routine {
    /// Whether the stub would accept a request of this size and complexity.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`], the stub's reply, for the wrong size or complexity.
    pub const fn check(&self, size: u32, complex: bool) -> Result<(), MigError> {
        let size_ok = match self.size {
            RequestSize::Fixed(exact) => size == exact,
            RequestSize::AtLeast(least) => size >= least,
            RequestSize::Unknown => true,
        };
        let complex_ok = match self.complex {
            Some(wanted) => wanted == complex,
            None => true,
        };
        if size_ok && complex_ok {
            Ok(())
        } else {
            Err(MigError::BadArguments)
        }
    }
}

/// The routine with this request id, if the server has it.
#[must_use]
pub fn routine_by_id(id: MessageId) -> Option<&'static Routine> {
    let routines = &table::ROUTINES;
    routines
        .binary_search_by_key(&id, |routine| routine.id)
        .ok()
        .map(|at| &routines[at])
}

/// How many routines the table has.
#[must_use]
pub const fn routine_count() -> usize {
    table::ROUTINES.len()
}

/// A routine's request: what the server decodes and a client encodes. The id, the table entry, the decoder and
/// the encoder of a routine are all reached from the one type, so they cannot disagree.
pub trait RequestMessage: Sized {
    /// The request's message id.
    const ID: MessageId;

    /// The routine's entry in the server's table.
    #[must_use]
    fn routine() -> Option<&'static Routine> {
        routine_by_id(Self::ID)
    }

    /// Read a request that has passed the generic check ([`Routine::check`]).
    ///
    /// # Errors
    ///
    /// Returns the error the server's stub would reply.
    fn decode(message: &Message<'_>) -> Result<Self, MigError>;

    /// The request as the relay forwards it.
    fn encode(&self) -> Vec<u8>;
}

/// A routine's reply, which the server builds.
pub trait ReplyMessage {
    /// The routine's request, whose id the reply's follows.
    type Request: RequestMessage;

    /// The reply payload.
    fn encode(&self) -> Vec<u8>;
}

/// Whether the server takes routines of `subsystem` on a port of this kind.
///
/// The session port serves `Rendezvous` routines as well as its own: Big Sur's WindowServer answered
/// `GetCoreGraphicsServerVersion` and `SessionDeathWatchPort` there (21 of 21 requests on that port in
/// the recording).
#[must_use]
pub const fn served_on(port: PortKind, subsystem: Subsystem) -> bool {
    use Subsystem::{Rendezvous, ServerRelocated, Services, ServicesRelocated, WindowServer};
    match port {
        PortKind::Service => matches!(subsystem, Rendezvous),
        PortKind::Session => matches!(subsystem, Rendezvous | WindowServer | ServerRelocated),
        PortKind::Connection => matches!(subsystem, Services | ServicesRelocated),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_complete_and_sorted() {
        let ids: Vec<MessageId> = table::ROUTINES.iter().map(|r| r.id).collect();
        assert_eq!(ids.len(), 656);
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
        let routine = routine_by_id(MessageId(29800)).unwrap();
        assert_eq!(routine.name, "NewConnectionPort");
        assert_eq!(routine.subsystem, Subsystem::WindowServer);
        assert_eq!(routine.size, RequestSize::AtLeast(68));
        assert_eq!(routine.complex, Some(true));
        assert_eq!(
            routine_by_id(MessageId(29010)).unwrap().size,
            RequestSize::Fixed(24)
        );
        assert!(
            routine_by_id(MessageId(1)).is_none(),
            "callback ids are not requests to us"
        );
        assert!(
            routine_by_id(MessageId(29100)).is_none(),
            "a reply id is not a routine"
        );
    }

    #[test]
    fn ports_serve_the_subsystems_big_sur_served_on_them() {
        use Subsystem::*;
        assert!(served_on(PortKind::Service, Rendezvous));
        assert!(!served_on(PortKind::Service, WindowServer));
        assert!(served_on(PortKind::Session, Rendezvous));
        assert!(served_on(PortKind::Session, WindowServer));
        assert!(served_on(PortKind::Session, ServerRelocated));
        assert!(!served_on(PortKind::Session, Services));
        assert!(served_on(PortKind::Connection, Services));
        assert!(served_on(PortKind::Connection, ServicesRelocated));
        assert!(!served_on(PortKind::Connection, WindowServer));
    }

    #[test]
    fn a_stub_refuses_the_wrong_size_or_complexity() {
        let fixed = routine_by_id(MessageId(29010)).unwrap();
        assert_eq!(fixed.check(24, false), Ok(()));
        assert_eq!(fixed.check(28, false), Err(MigError::BadArguments));
        assert_eq!(fixed.check(24, true), Err(MigError::BadArguments));
        let variable = routine_by_id(MessageId(29800)).unwrap();
        assert_eq!(variable.check(96, true), Ok(()));
        assert_eq!(variable.check(64, true), Err(MigError::BadArguments));
        assert_eq!(variable.check(96, false), Err(MigError::BadArguments));
    }
}
