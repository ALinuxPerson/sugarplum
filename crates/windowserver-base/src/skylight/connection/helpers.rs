//! What the connection-level routines use to answer, and what tells those concerned of a change of the key focus.

use sugarplum_models::{
    ConnectionId, DisplayId, ProcessSerialNumber, ReturnCode, SpaceId, StructuralRegionId,
    SymbolicHotKey,
};
use sugarplum_skylight_protocol::connection::event_stream::ProcessNotification;
use sugarplum_skylight_protocol::connection::{HotKeyRepresentation, LAST_SYMBOLIC_HOT_KEY};
use sugarplum_skylight_protocol::session::display_state::DisplayRecord;

use crate::hot_keys::default_hot_key;
use crate::skylight::refusal::{Reason, Refusal};
use crate::skylight::session::system_state;
use crate::structural_regions::StructuralRegion;
use crate::{
    AppConnection, Backings, KeyFocusEvent, KeyFocusHolder, KeyFocusNotice, Outgoing, Window,
    WindowServer,
};

/// Implements [`Handler`] for the routines that only store what was sent, on the sender's connection.
macro_rules! stored_on_connection {
    ($($request:ty => |$app:ident, $sent:ident| $store:expr;)*) => {
        $(impl Handler for $request {
            const OUTCOME: Outcome = Outcome::Stored;

            fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
                let ($app, $sent) = (cx.app()?, self);
                $store;
                Ok(())
            }
        })*
    };
}
pub(super) use stored_on_connection;

/// Implements [`Handler`] for the routines that only store what was sent, on a structural region of the sender's.
macro_rules! stored_on_region {
    ($($request:ty => |$region:ident, $sent:ident| $store:expr;)*) => {
        $(impl Handler for $request {
            const OUTCOME: Outcome = Outcome::Stored;

            fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
                cx.app()?;
                let $sent = self;
                cx.server
                    .structural_change(cx.client, $sent.id, |$region| $store);
                Ok(())
            }
        })*
    };
}
pub(super) use stored_on_region;

impl<B: Backings> WindowServer<B> {
    /// The windows of the connection `cid`, or all of them for 0, that are ordered in or that are not, front to back.
    pub(super) fn windows_by_order(
        &self,
        cid: ConnectionId,
        ordered_in: bool,
    ) -> impl Iterator<Item = &Window> {
        self.windows_front_to_back()
            .into_iter()
            .filter(move |win| cid == ConnectionId(0) || win.owner() == cid)
            .filter(move |win| win.is_ordered_in() == ordered_in)
    }

    /// The application a connection is part of.
    pub(super) fn application_of(&self, client: ConnectionId) -> Option<ProcessSerialNumber> {
        self.connections.app(client).and_then(AppConnection::psn)
    }

    /// Whether a connection can use a cursor by this name: one of its own, of the session's or of the system's.
    pub(super) fn knows_cursor(&self, client: ConnectionId, name: &str) -> bool {
        let own = self.connections.app(client).map(|app| &app.cursors);
        own.is_some_and(|own| own.contains(name)) || self.cursors.knows(name)
    }

    /// What `GetDisplaySystemState` says of a display, or `None` if there is no such one.
    pub(super) fn display_record(&mut self, id: DisplayId) -> Option<DisplayRecord> {
        let config = self.display();
        let seeds = self.display_description.seeds(config);
        let displays = system_state(config, seeds).displays;
        displays.into_iter().find(|display| display.id == id)
    }

    /// How a symbolic hot key is pressed, or why a request for it is refused: 1007 for an id past the last
    /// one, and 1000 for one this server has no default for, which Apple's has.
    pub(super) fn symbolic_hot_key(
        &self,
        hot_key: SymbolicHotKey,
    ) -> Result<HotKeyRepresentation, Refusal> {
        if hot_key > LAST_SYMBOLIC_HOT_KEY {
            return Err(Reason::NoSymbolicHotKey(hot_key).with(ReturnCode::CG_RANGE_CHECK));
        }
        default_hot_key(hot_key)
            .ok_or(Reason::HotKeyWithoutDefault(hot_key).with(ReturnCode::CG_FAILURE))
    }

    /// Change a structural region the client added.
    pub(super) fn structural_change(
        &mut self,
        client: ConnectionId,
        id: StructuralRegionId,
        change: impl FnOnce(&mut StructuralRegion),
    ) {
        match self.structural_regions.owned_mut(client, id) {
            Some(region) => change(region),
            None => tracing::debug!(
                id = id.0,
                cid = client.0,
                "structural region change for no region of this connection"
            ),
        }
    }

    /// Tell a connection what a change of the key focus is for it, if it asked for that with `SetNotifications`. One that only
    /// asked to hear of the typing focus is told that instead.
    pub(crate) fn key_focus_changed(&mut self, notice: KeyFocusNotice, fx: &mut Outgoing) {
        let receiver = match notice.to {
            KeyFocusHolder::Connection(to) => self.pid_of(to).map(|pid| (to, pid)),
            KeyFocusHolder::FrontApp(front) => front
                .and_then(|pid| self.connections.psn_of(pid))
                .and_then(|psn| self.connections.application(psn)),
        };
        let Some((to, pid)) = receiver else { return };
        let Some(app) = self.connections.app(to) else {
            return;
        };
        let wants = |kind: ProcessNotification| app.notifications.intersects(kind.interest());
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
            KeyFocusHolder::Connection(cid) => (self.application_of(cid), self.pid_of(cid)),
            KeyFocusHolder::FrontApp(pid) => {
                (pid.and_then(|pid| self.connections.psn_of(pid)), pid)
            }
        };
        let subject = (psn.unwrap_or_default(), holder.unwrap_or_default());
        self.queue_process_notification((to, pid), kind, value, subject, &mut fx.deliveries);
    }
}

/// The ids of Spaces as a reply has them.
pub(super) fn space_ids(spaces: &[SpaceId]) -> Vec<u8> {
    spaces
        .iter()
        .flat_map(|space| space.0.to_le_bytes())
        .collect()
}

/// The status for a display that does not exist, which is the one that the routines about a display's Spaces have for it.
/// Which one Apple's server has is not known.
pub(super) const UNKNOWN_DISPLAY: ReturnCode = ReturnCode::CG_ILLEGAL_ARGUMENT;
