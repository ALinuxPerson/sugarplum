//! Telling LaunchServices which app is in front.
//!
//! On Big Sur WindowServer tells it whenever the front process changes (`_CPXSetFrontProcess` and `_SetFrontProcessRec` call
//! `_LSSetFrontApplication`), and the apps rely on it: HIToolbox takes a press on the menu bar for one only in the app that
//! LaunchServices has in front, and AppKit asks who owns the bar while it handles its activation. Our server runs outside
//! Darling and cannot call LaunchServices, so the relay does it ([`ServerMessage::MachFrontApp`]). An app that has
//! not registered an application has no serial number to name it by, and is not reported.
//!
//! The app must not hear of its activation before LaunchServices has, so its activation record is held until the relay has
//! answered, or for [`FRONT_REPORT_TIMEOUT`] at most. Everything queued for the app after it, such as the click that
//! activated it, is held behind it. There is one front app, so at most one connection has records held: the next activation
//! or deactivation releases them, and they go with the connection. A relay that goes away releases them too.

use std::time::Duration;

use sugarplum_ipc::ServerMessage;
use sugarplum_ipc::mach::FrontAppOutcome;
use sugarplum_models::{ConnectionId, HostTime, Pid, ProcessSerialNumber, ReturnCode, Seq};

use crate::event_queue::EventQueue;
use crate::{Backings, Delivery, Outgoing, WindowServer};

/// The longest an app's activation is held back for the relay's answer.
pub const FRONT_REPORT_TIMEOUT: Duration = Duration::from_millis(250);

/// The front app reports of the session.
#[derive(Default)]
pub(crate) struct FrontReports {
    /// The relay's control socket, once a request has come on it.
    relay: Option<ConnectionId>,
    last_token: Seq,
    held: Option<Held>,
}

/// The front app while its report is not answered, and its records from the activation on.
struct Held {
    token: Seq,
    client: ConnectionId,
    pid: Pid,
    psn: ProcessSerialNumber,
    since: HostTime,
    records: EventQueue,
}

impl FrontReports {
    /// Take `client` for the relay's control socket, unless there is one: the requests that belong to no connection come on
    /// it, and each app makes some before its first connection.
    pub(crate) fn note_relay(&mut self, client: ConnectionId) {
        self.relay.get_or_insert(client);
    }

    /// Note that `client` is an app's connection and so not the control socket.
    pub(crate) fn note_connection(&mut self, client: ConnectionId) {
        self.relay.take_if(|relay| *relay == client);
    }

    /// Forget a connection that closed, with the records held for it. Returns whether it was the relay's control socket.
    pub fn forget_connection(&mut self, client: ConnectionId) -> bool {
        self.held.take_if(|held| held.client == client);
        self.relay.take_if(|relay| *relay == client).is_some()
    }

    /// The queue that takes the records of `client` while they are held.
    pub(crate) fn queue_of(&mut self, client: ConnectionId) -> Option<&mut EventQueue> {
        self.held
            .as_mut()
            .filter(|held| held.client == client)
            .map(|held| &mut held.records)
    }
}

impl<B: Backings> WindowServer<B> {
    /// Tell the server what time it is, which it needs for what it stamps and waits for between inputs. The effects are of
    /// a front app report that has taken too long.
    pub fn advance(&mut self, now: HostTime) -> Outgoing {
        self.advance_clock(now);
        let mut fx = Outgoing::default();
        if let Some(held) = &self.front_reports.held
            && self.clock.saturating_duration_since(held.since) >= FRONT_REPORT_TIMEOUT
        {
            tracing::warn!(
                pid = held.pid.0,
                psn = %held.psn,
                token = %held.token,
                timeout = ?FRONT_REPORT_TIMEOUT,
                "the relay has not answered a front app report: the app is activated without it"
            );
            self.release_held(&mut fx.deliveries);
        }
        fx
    }

    /// Whether an app's activation waits for the relay, so that [`Self::advance`] must be called until it does not.
    pub const fn awaits_front_report(&self) -> bool {
        self.front_reports.held.is_some()
    }

    /// The process of the Mach connection `client` is now in front: ask the relay to tell LaunchServices, and hold what is
    /// queued for the connection from here on.
    pub(crate) fn report_front_app(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        out: &mut Vec<Delivery>,
    ) {
        let Some(relay) = self.front_reports.relay else {
            tracing::warn!(
                pid = pid.0,
                "no relay to report the front app to LaunchServices"
            );
            return;
        };
        let Some(psn) = self.connections.psn_of(pid) else {
            tracing::warn!(
                pid = pid.0,
                "the front app has no serial number: not reported to LaunchServices"
            );
            return;
        };
        // 0 is no token.
        let token = Seq(self.front_reports.last_token.0.wrapping_add(1).max(1));
        self.front_reports.last_token = token;
        self.front_reports.held = Some(Held {
            token,
            client,
            pid,
            psn,
            since: self.clock,
            records: EventQueue::new(),
        });
        tracing::debug!(pid = pid.0, %psn, %token, "reporting the front app");
        out.push(Delivery {
            to: relay,
            message: ServerMessage::MachFrontApp { psn, token },
        });
    }

    /// The relay has answered a report. Only the newest one still holds anything.
    pub(crate) fn front_app_reported(
        &mut self,
        client: ConnectionId,
        token: Seq,
        outcome: FrontAppOutcome,
    ) -> Outgoing {
        let mut fx = Outgoing::default();
        if self.front_reports.relay != Some(client) {
            peer_warn!(self, client, "front app answer", cid = client.0, %token, "a front app answer from a client that is not the relay");
            return fx;
        }
        let Some(held) = self
            .front_reports
            .held
            .as_ref()
            .filter(|held| held.token == token)
        else {
            tracing::debug!(%token, ?outcome, "answer to a front app report nobody waits for");
            return fx;
        };
        let (pid, psn) = (held.pid.0, held.psn);
        if outcome == FrontAppOutcome::Told(ReturnCode::SUCCESS) {
            tracing::info!(pid, %psn, %token, "reported front app");
        } else {
            tracing::warn!(pid, %psn, %token, ?outcome, "LaunchServices was not told of the front app");
        }
        self.release_held(&mut fx.deliveries);
        fx
    }

    /// Queue what is held for the front app after what it has, and wake it.
    pub(crate) fn release_held(&mut self, out: &mut Vec<Delivery>) {
        let Some(held) = self.front_reports.held.take() else {
            return;
        };
        let Some(app) = self.connections.app_mut(held.client) else {
            return;
        };
        if app.events.append(held.records) {
            crate::event_queue::warn_dropped(held.client, held.pid);
        }
        self.wake_for_events(held.client, held.pid, out);
    }

    /// A socket closed: drop what is held for it, and release what waits for it if it was the relay's.
    pub(crate) fn front_report_client_left(
        &mut self,
        client: ConnectionId,
        out: &mut Vec<Delivery>,
    ) {
        if self.front_reports.forget_connection(client) {
            if let Some(held) = &self.front_reports.held {
                tracing::warn!(pid = held.pid.0, psn = %held.psn, "the relay left with a front app report unanswered");
            }
            self.release_held(out);
        }
    }
}
