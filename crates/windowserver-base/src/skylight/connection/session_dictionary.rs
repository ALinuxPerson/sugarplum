//! The session's description for a client.

use sugarplum_skylight_protocol::connection::{CopySessionClientDictionary, session_dictionary};
use sugarplum_skylight_protocol::replies::ArrayReply;

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

/// The server's own session: its user, and the request's audit session and uid, echoed.
impl Handler for CopySessionClientDictionary {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(ArrayReply::new(session_dictionary(
            &self,
            cx.server.session.user(),
        )))
    }
}
