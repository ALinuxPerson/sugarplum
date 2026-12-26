//! Who has the keys: the routines that take them from the front app and give them back, and the events that tell those
//! concerned.

use sugarplum_models::{ConnectionId, KeyFocusId, ProcessSerialNumber, ReturnCode};
use sugarplum_skylight_protocol::connection::event_stream::ProcessNotification;
use sugarplum_skylight_protocol::connection::{
    ReleaseKeyFocusWithID, StealKeyFocusReturningID, StealKeyFocusReturningIDReply, key_focus_reply,
};
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::window::done;
use sugarplum_windowserver_base::{Backings, KeyFocusEvent, KeyFocusHolder, KeyFocusNotice};

use super::MachConnection;
use crate::limits::MAX_KEY_FOCUS_PER_CONNECTION;
use crate::request::{Answer, reply};
use crate::{MachWindowServer, Outgoing};

impl<B: Backings> MachWindowServer<B> {
    /// `StealKeyFocusReturningID`.
    pub(super) fn steal_key_focus(
        &mut self,
        client: ConnectionId,
        request: StealKeyFocusReturningID,
        fx: &mut Outgoing,
    ) -> Vec<u8> {
        let refuse = |code| status_reply(StealKeyFocusReturningID::ID, code);
        if self.application_of(client).is_none() {
            return refuse(ReturnCode::PROC_NOT_FOUND);
        }
        if self.server.key_focus_count(client) >= MAX_KEY_FOCUS_PER_CONNECTION {
            peer_warn!(
                self,
                client,
                "key focus limit",
                cid = client.0,
                "StealKeyFocusReturningID refused: over the limit"
            );
            return refuse(ReturnCode::CG_FAILURE);
        }
        let taken = self.change(fx, |server, effects| {
            server.take_key_focus(client, request.options, effects)
        });
        let Some(id) = taken else {
            return refuse(ReturnCode::CG_INVALID_OPERATION);
        };
        ReplyMessage::encode(&StealKeyFocusReturningIDReply { id })
    }

    /// `ReleaseKeyFocusWithID`. Unlike Apple's server, which releases any id for anyone, this answers another connection's id
    /// like an unknown one: no client can take the keys away from another.
    pub(super) fn release_key_focus(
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
        let released = self.change(fx, |server, effects| {
            server.release_key_focus(client, request.id, effects)
        });
        if !released {
            return refuse(ReturnCode::CG_INVALID_OPERATION);
        }
        done::<ReleaseKeyFocusWithID>()
    }

    /// `GetKeyFocusProcess`: the process that took the keys or else the front app, if it registered an application.
    pub(super) fn key_focus_process(&self) -> Answer {
        let psn = match self.server.key_focus_taker() {
            Some(taker) => self.application_of(taker),
            None => self
                .server
                .active_pid()
                .and_then(|pid| self.clients.psn_of(pid)),
        };
        reply(key_focus_reply(psn.unwrap_or_default(), psn.is_some()))
    }

    /// Tell a connection what a change of the key focus is for it, if it asked for that with `SetNotifications`. One that only
    /// asked to hear of the typing focus is told that instead.
    pub(crate) fn key_focus_changed(&mut self, notice: KeyFocusNotice, fx: &mut Outgoing) {
        let receiver = match notice.to {
            KeyFocusHolder::Connection(to) => self.server.pid_of(to).map(|pid| (to, pid)),
            KeyFocusHolder::FrontApp(front) => front
                .and_then(|pid| self.clients.psn_of(pid))
                .and_then(|psn| self.clients.application(psn)),
        };
        let Some((to, pid)) = receiver else { return };
        let Some(mach) = self.clients.mach(to) else {
            return;
        };
        let wants = |kind: ProcessNotification| mach.notifications.intersects(kind.interest());
        let typing = ProcessNotification::TYPING_FOCUS_CHANGED;
        // With the value of the typing focus event for the same change: whether the receiver has it now.
        let (kind, gained) = match notice.event {
            KeyFocusEvent::Taken => (ProcessNotification::KEY_FOCUS_TAKEN, false),
            KeyFocusEvent::Displaced => (ProcessNotification::KEY_FOCUS_DISPLACED, false),
            KeyFocusEvent::Returned => (ProcessNotification::KEY_FOCUS_RETURNED, true),
            KeyFocusEvent::TypingGained => (typing, true),
            KeyFocusEvent::TypingLost => (typing, false),
        };
        let (kind, value) = if wants(kind) {
            (kind, notice.typing)
        } else if notice.typing_changed && wants(typing) {
            (typing, gained)
        } else {
            return;
        };
        let (psn, holder) = match notice.holder {
            KeyFocusHolder::Connection(cid) => (self.application_of(cid), self.server.pid_of(cid)),
            KeyFocusHolder::FrontApp(pid) => (pid.and_then(|pid| self.clients.psn_of(pid)), pid),
        };
        let subject = (psn.unwrap_or_default(), holder.unwrap_or_default());
        self.queue_process_notification((to, pid), kind, value, subject, &mut fx.deliveries);
    }

    /// The application a Mach connection is part of.
    fn application_of(&self, client: ConnectionId) -> Option<ProcessSerialNumber> {
        self.clients.mach(client).and_then(MachConnection::psn)
    }
}
