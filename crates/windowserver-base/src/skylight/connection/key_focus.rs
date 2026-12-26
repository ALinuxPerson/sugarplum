//! Who has the keys: the routines that take them from the front app and give them back.

use sugarplum_models::{KeyFocusId, ReturnCode};
use sugarplum_skylight_protocol::connection::{
    GetKeyFocusProcess, GetKeyFocusProcessReply, ReleaseKeyFocusWithID, StealKeyFocusReturningID,
    StealKeyFocusReturningIDReply,
};

use crate::Backings;
use crate::limits::MAX_KEY_FOCUS_PER_CONNECTION;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

/// The process that took the keys or else the front app, if it registered an application.
impl Handler for GetKeyFocusProcess {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let psn = match cx.server.key_focus_taker() {
            Some(taker) => cx.server.application_of(taker),
            None => cx
                .server
                .active_pid()
                .and_then(|pid| cx.server.connections.psn_of(pid)),
        };
        Ok(GetKeyFocusProcessReply {
            psn: psn.unwrap_or_default(),
            has_focus: psn.is_some(),
        })
    }
}

impl Handler for StealKeyFocusReturningID {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        if cx.server.application_of(cx.client).is_none() {
            return Err(ReturnCode::PROC_NOT_FOUND.into());
        }
        if cx.server.key_focus_count(cx.client) >= MAX_KEY_FOCUS_PER_CONNECTION {
            peer_warn!(
                cx.server,
                cx.client,
                "key focus limit",
                cid = cx.client.0,
                "StealKeyFocusReturningID refused: over the limit"
            );
            return Err(ReturnCode::CG_FAILURE.into());
        }
        let taken = cx.server.take_key_focus(cx.client, self.options, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(StealKeyFocusReturningIDReply {
            id: taken.ok_or(ReturnCode::CG_INVALID_OPERATION)?,
        })
    }
}

/// Unlike Apple's server, which releases any id for anyone, this answers another connection's id like an unknown one: no client
/// can take the keys away from another.
impl Handler for ReleaseKeyFocusWithID {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        if cx.server.application_of(cx.client).is_none() {
            return Err(ReturnCode::PROC_NOT_FOUND.into());
        }
        if self.id == KeyFocusId(0) {
            return Err(ReturnCode::PARAM_ERR.into());
        }
        let released = cx.server.release_key_focus(cx.client, self.id, cx.fx);
        cx.server.tell_clients(cx.fx);
        if !released {
            return Err(ReturnCode::CG_INVALID_OPERATION.into());
        }
        Ok(())
    }
}
