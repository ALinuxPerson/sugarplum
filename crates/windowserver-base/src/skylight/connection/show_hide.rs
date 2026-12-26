//! Show and hide requests between processes.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::connection::{
    AppShowHideOp, CompleteServiceReq, DequeueHideOrShowServiceReq,
    DequeueHideOrShowServiceReqReply,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;
use crate::{Backings, ServiceRequest};

/// Dequeueing took the request off the queue already: completing is the client's acknowledgement.
impl Handler for CompleteServiceReq {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        Ok(())
    }
}

/// Queue a show or hide request for the process it names; the target finds it with `DequeueHideOrShowServiceReq`. Nothing
/// wakes the target yet: that needs the event path.
///
/// Big Sur has no queue: one request waits for each process, and a newer one replaces it. The limit is ours, with Big Sur's
/// status for a request that it can't deliver.
impl Handler for AppShowHideOp {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let psn = self.psn;
        // Asked for: 2 to hide, 3 and 7 to show, 4 to hide the others and 6 to show all, as 3 does for psn 0:0. The target
        // gets 2 to hide and 3 to show. Ours passes the others on to the named process as they are, which Big Sur doesn't: it
        // carries 4 and 6 out for every process concerned, and answers 5 and any other number with 0 and does nothing.
        let op = match self.op {
            7 => 3,
            2 => 2,
            unrecorded => {
                tracing::debug!(op = unrecorded, psn = %psn, "show or hide operation in no recording passed on as it is");
                unrecorded
            }
        };
        let target = cx.server.connections.application(psn);
        let Some((target, _)) = target else {
            // Not a refusal: Big Sur answers 0 too for a process that does not exist.
            peer_warn!(cx.server, cx.client, "show or hide request for an unknown process", op = self.op, psn = %psn, "AppShowHideOp for an unknown process");
            return Ok(());
        };
        let connections = &mut cx.server.connections;
        if !connections.queue_service_request(target, op, psn) {
            let reason = Reason::ShowHideLimit { op: self.op, psn };
            return Err(reason.with(ReturnCode::PROC_NOT_FOUND));
        }
        Ok(())
    }
}

/// Take the oldest show or hide request. Empty queue: the recordings only show a request being there, so the answer for none is
/// zeros.
impl Handler for DequeueHideOrShowServiceReq {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let next = cx.app()?.service_requests.pop_front();
        let ServiceRequest { id, op, psn } = next.unwrap_or_default();
        Ok(DequeueHideOrShowServiceReqReply { op, id, psn })
    }
}
