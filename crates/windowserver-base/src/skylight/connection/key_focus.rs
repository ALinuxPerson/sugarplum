//! Who has the keys: the routines that take them from the front app and give them back.

use sugarplum_models::{ConnectionId, KeyFocusId, ReturnCode};
use sugarplum_skylight_protocol::connection::{
    GetKeyFocusProcessReply, ReleaseKeyFocusWithID, StealKeyFocusReturningID,
    StealKeyFocusReturningIDReply,
};
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::replies::done;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};

use crate::limits::MAX_KEY_FOCUS_PER_CONNECTION;
use crate::skylight::helpers::{Answer, reply};
use crate::{Backings, Outgoing, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// `GetKeyFocusProcess`: the process that took the keys or else the front app, if it registered an application.
    pub(crate) fn key_focus_process(&self) -> Answer {
        let psn = match self.key_focus_taker() {
            Some(taker) => self.application_of(taker),
            None => self
                .active_pid()
                .and_then(|pid| self.connections.psn_of(pid)),
        };
        reply(ReplyMessage::encode(&GetKeyFocusProcessReply {
            psn: psn.unwrap_or_default(),
            has_focus: psn.is_some(),
        }))
    }

    /// `StealKeyFocusReturningID`.
    pub(crate) fn steal_key_focus(
        &mut self,
        client: ConnectionId,
        request: StealKeyFocusReturningID,
        fx: &mut Outgoing,
    ) -> Vec<u8> {
        let refuse = |code| status_reply(StealKeyFocusReturningID::ID, code);
        if self.application_of(client).is_none() {
            return refuse(ReturnCode::PROC_NOT_FOUND);
        }
        if self.key_focus_count(client) >= MAX_KEY_FOCUS_PER_CONNECTION {
            peer_warn!(
                self,
                client,
                "key focus limit",
                cid = client.0,
                "StealKeyFocusReturningID refused: over the limit"
            );
            return refuse(ReturnCode::CG_FAILURE);
        }
        let taken = self.take_key_focus(client, request.options, fx);
        self.tell_clients(fx);
        let Some(id) = taken else {
            return refuse(ReturnCode::CG_INVALID_OPERATION);
        };
        ReplyMessage::encode(&StealKeyFocusReturningIDReply { id })
    }

    /// `ReleaseKeyFocusWithID`. Unlike Apple's server, which releases any id for anyone, this answers another connection's id
    /// like an unknown one: no client can take the keys away from another.
    pub(crate) fn answer_release_key_focus(
        &mut self,
        client: ConnectionId,
        request: ReleaseKeyFocusWithID,
        fx: &mut Outgoing,
    ) -> Vec<u8> {
        let refuse = |code| status_reply(ReleaseKeyFocusWithID::ID, code);
        if self.application_of(client).is_none() {
            return refuse(ReturnCode::PROC_NOT_FOUND);
        }
        if request.id == KeyFocusId(0) {
            return refuse(ReturnCode::PARAM_ERR);
        }
        let released = self.release_key_focus(client, request.id, fx);
        self.tell_clients(fx);
        if !released {
            return refuse(ReturnCode::CG_INVALID_OPERATION);
        }
        done::<ReleaseKeyFocusWithID>()
    }
}
