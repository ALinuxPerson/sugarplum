//! How a routine is answered: the trait that each routine's request implements, what its handler is given, and what it
//! gives back. [`run`] is the one place that turns an answer into bytes.

use sugarplum_models::{ConnectionId, MessageId, Pid, PortKind, ReturnCode};
use sugarplum_skylight_protocol::message::{MigError, status_reply};
use sugarplum_skylight_protocol::routine::{Reply, RequestMessage, routine_by_id};

use crate::{AppConnection, Backings, Outgoing, WindowServer};

/// Who sent a request, and what answering it can reach.
pub(super) struct Cx<'a, B> {
    pub server: &'a mut WindowServer<B>,
    /// The connection whose socket the request came on.
    pub client: ConnectionId,
    pub pid: Pid,
    /// The port it came on, for the log.
    pub port: PortKind,
    /// What the clients are sent, which the reply itself is not part of.
    pub fx: &'a mut Outgoing,
}

impl<B: Backings> Cx<'_, B> {
    /// The sender's connection, or the error for a sender that has none.
    pub fn app(&mut self) -> Result<&mut AppConnection, MigError> {
        let app = self.server.connections.app_mut(self.client);
        app.ok_or(MigError::BadArguments)
    }
}

/// What a handler gives back: the routine's reply, or, for a request that is refused, the status that is all of the reply
/// then. A MIG error is a status too.
pub(super) type Answer<R> = Result<<R as RequestMessage>::Reply, ReturnCode>;

/// Answers one routine. The type of its request implements it.
pub(super) trait Handler: RequestMessage {
    /// How the routine is answered, for the log.
    const OUTCOME: Outcome;

    /// Carry the request out.
    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self>;
}

/// How a routine was answered, for the log line the exploratory run reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display)]
#[display(rename_all = "lowercase")]
pub(super) enum Outcome {
    /// From the server's own state, or by an action on it.
    Answered,
    /// Kept on the connection, to drive events later.
    Stored,
    /// A stand-in: the content is not known yet.
    Provisional,
    /// Not written yet.
    Unhandled,
}

/// Log a request, answer it, and return the payload of the reply, if the routine has one.
pub(super) fn run<R: Handler, B: Backings>(request: R, cx: &mut Cx<'_, B>) -> Option<Vec<u8>> {
    log_request(R::ID, cx, R::OUTCOME);
    match request.answer(cx) {
        Ok(reply) => reply.payload(),
        Err(code) => Some(status_reply(R::ID, code)),
    }
}

/// One line per request for the exploratory run's summary: first use, counts, and how each was answered.
pub(super) fn log_request<B>(id: MessageId, cx: &Cx<'_, B>, outcome: Outcome) {
    tracing::debug!(
        "mach routine={} id={} port={:?} pid={} outcome={}",
        routine_by_id(id).map_or("?", |routine| routine.name),
        id,
        cx.port,
        cx.pid.0,
        outcome
    );
}
