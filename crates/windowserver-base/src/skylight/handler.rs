//! How a routine is answered: the trait that each routine's request implements, what its handler is given, and what it
//! gives back. Answers stay typed up to [`mach_request`](WindowServer::mach_request), the one place that makes bytes of them.

use sugarplum_models::{ConnectionId, MessageId, Pid, PortKind};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::routine::{RequestMessage, routine_by_id};

use crate::skylight::refusal::{Reason, Refusal};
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
    /// The sender's connection, or the refusal for a sender that has none.
    pub fn app(&mut self) -> Result<&mut AppConnection, Refusal> {
        let app = self.server.connections.app_mut(self.client);
        app.ok_or(Reason::NotConnected.with(MigError::BadArguments))
    }
}

/// What a handler gives back: the routine's reply, or, for a request that is refused, why and with which status, which is all
/// of the reply then.
pub(super) type Answer<R> = Result<<R as RequestMessage>::Reply, Refusal>;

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

/// Log a request and answer it.
pub(super) fn run<R: Handler, B: Backings>(request: R, cx: &mut Cx<'_, B>) -> Answer<R> {
    log_request(R::ID, cx, R::OUTCOME);
    request.answer(cx)
}

/// Answer a call: [`run`] the handler of the request it holds, and return the reply in the variant of the same name. Every
/// variant of the call is named once, so one without a handler does not compile, and none is answered as another.
///
/// The top level has `groups` too, each with its own dispatcher, and `otherwise` for the call that has no handler.
macro_rules! dispatch {
    ($call:expr, $cx:expr, $calls:ident => $replies:ident {
        $($variant:ident),+ $(,)?
    }
    $(groups {
        $($group:ident: $dispatcher:path),+ $(,)?
    }
    otherwise {
        $other:ident($held:ident) => $answer:expr $(,)?
    })?) => {
        match $call {
            $($calls::$variant(request) => {
                $crate::skylight::handler::run(request, $cx).map($replies::$variant)
            })+
            $($($calls::$group(call) => $dispatcher(call, $cx).map($replies::$group),)+
            $calls::$other($held) => $answer,)?
        }
    };
}
pub(super) use dispatch;

/// A routine's name for the log.
pub(super) fn routine_name(id: MessageId) -> &'static str {
    routine_by_id(id).map_or("?", |routine| routine.name)
}

/// One line per request for the exploratory run's summary: first use, counts, and how each was answered.
pub(super) fn log_request<B>(id: MessageId, cx: &Cx<'_, B>, outcome: Outcome) {
    tracing::debug!(
        "mach routine={} id={} port={:?} pid={} outcome={}",
        routine_name(id),
        id,
        cx.port,
        cx.pid.0,
        outcome
    );
}
