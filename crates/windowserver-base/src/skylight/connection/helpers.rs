//! What the connection-level routines use to answer, and what tells those concerned of a change of the key focus.

use sugarplum_models::{
    ConnectionId, DisplayId, EventFlags, ProcessSerialNumber, ReturnCode, StructuralRegionId,
    SymbolicHotKey, VirtualKeycode,
};
use sugarplum_skylight_protocol::connection::event_stream::ProcessNotification;
use sugarplum_skylight_protocol::connection::{
    ConnectionCall, HotKeyRepresentation, HotKeyTrigger, KeyEquivalent, LAST_SYMBOLIC_HOT_KEY,
};
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::display_state::DisplayRecord;

use crate::skylight::handler::Outcome;
use crate::skylight::helpers::{Answer, reply};
use crate::skylight::session::system_state;
use crate::structural_regions::StructuralRegion;
use crate::{
    AppConnection, Backings, KeyFocusEvent, KeyFocusHolder, KeyFocusNotice, Outgoing, Window,
    WindowServer,
};

/// The cursor names registered before any client registers one: the ones the recordings asked about and always found (16 and
/// 4 replies). `com.apple.cursor.34`, found in 1 of 4, is not among them: TextEdit registers it itself where it is not found
/// (`RegisterCursorImages`), and the one time it was found is in the recording made minutes after another TextEdit had.
const SYSTEM_CURSORS: [&str; 2] = [
    "com.apple.coregraphics.Arrow",
    "com.apple.coregraphics.IBeam",
];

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
        own.is_some_and(|own| own.contains(name))
            || self.session.cursors.contains(name)
            || SYSTEM_CURSORS.contains(&name)
    }

    /// What `GetDisplaySystemState` says of a display, or `None` if there is no such one.
    pub(super) fn display_record(&mut self, id: DisplayId) -> Option<DisplayRecord> {
        let config = self.display();
        let seeds = self.display_description.seeds(config);
        let displays = system_state(config, seeds).displays;
        displays.into_iter().find(|display| display.id == id)
    }

    /// How a symbolic hot key is pressed, or the reply that refuses the request `R` for it: 1007 for an id past the last
    /// one, and 1000 for one this server has no default for, which Apple's has.
    pub(super) fn symbolic_hot_key<R: RequestMessage>(
        &mut self,
        client: ConnectionId,
        hot_key: SymbolicHotKey,
    ) -> Result<HotKeyRepresentation, Vec<u8>> {
        /// What a symbolic hot key is pressed with before anyone changes it: an entry of the defaults table in Apple's
        /// server. Only those a recorded client asks about are here. Nothing in this server changes one.
        const fn default_hot_key(hot_key: SymbolicHotKey) -> Option<HotKeyRepresentation> {
            const fn key(character: u16, key_code: u16, modifiers: u32) -> HotKeyTrigger {
                HotKeyTrigger::Key(KeyEquivalent {
                    character,
                    key_code: VirtualKeycode(key_code),
                    modifiers: EventFlags::from_bits_retain(modifiers),
                })
            }
            const ANY: u16 = KeyEquivalent::ANY_CHARACTER;
            let trigger = match hot_key.0 {
                0x07 => key(ANY, 0x78, 0x84_0000),
                0x09 => key(ANY, 0x76, 0x84_0000),
                0x0a => key(ANY, 0x60, 0x84_0000),
                0x0b => key(ANY, 0x61, 0x84_0000),
                0x0d => key(ANY, 0x62, 0x84_0000),
                0x1b => key(0x60, 0x32, 0x10_0000),
                0x32 => key(0x20, 0x31, 0x14_0000),
                0x33 => key(0x27, 0x32, 0x18_0000),
                0x34 => key(0x64, 0x02, 0x18_0000),
                0x3c => key(0x20, 0x31, 0x4_0000),
                0x3d => key(0x20, 0x31, 0xc_0000),
                0x5f => key(ANY, 0x68, 0),
                0x60 => key(ANY, 0x66, 0),
                0x61 => key(0xf746, 0x72, 0x80_0000),
                0x62 => key(0x2f, 0x2c, 0x12_0000),
                0xa4 => HotKeyTrigger::Modifiers {
                    up: EventFlags::from_bits_retain(0x1e_0000),
                    down: EventFlags::SECONDARY_FN,
                },
                _ => return None,
            };
            Some(HotKeyRepresentation { trigger, flags: 8 })
        }

        if hot_key > LAST_SYMBOLIC_HOT_KEY {
            return Err(status_reply(R::ID, ReturnCode::CG_RANGE_CHECK));
        }
        default_hot_key(hot_key).ok_or_else(|| {
            peer_warn!(
                self,
                client,
                "symbolic hot key without a default",
                cid = client.0,
                hot_key = hot_key.0,
                routine = R::routine().map(|routine| routine.name),
                "symbolic hot key request refused: this server has no default for the hot key"
            );
            status_reply(R::ID, ReturnCode::CG_FAILURE)
        })
    }

    /// Whether a symbolic hot key is on: every one the server knows of, until a client turns it off.
    pub(super) fn symbolic_hot_key_enabled(&self, hot_key: SymbolicHotKey) -> bool {
        hot_key <= LAST_SYMBOLIC_HOT_KEY && !self.disabled_hot_keys.contains(&hot_key)
    }

    /// Change a structural region the client added.
    pub(super) fn structural_change(
        &mut self,
        client: ConnectionId,
        id: StructuralRegionId,
        change: impl FnOnce(&mut StructuralRegion),
    ) {
        match self.structural.get_mut(&id) {
            Some(region) if region.owner == client => change(region),
            _ => tracing::debug!(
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

pub(in crate::skylight) const fn outcome(call: &ConnectionCall) -> Outcome {
    use ConnectionCall as C;
    match call {
        C::OnScreenCount(_)
        | C::WindowList(_)
        | C::HotKeyEnabled(_)
        | C::HotKeyRepresentation(_)
        | C::HotKeyValue(_)
        | C::HotKeyValues(_)
        | C::RegisterColorSpace(_)
        | C::SeedValid(_)
        | C::KeyFocus(_)
        | C::StealKeyFocus(_)
        | C::ReleaseKeyFocus(_)
        | C::PresetCount(_)
        | C::ThermallyLimited(_)
        | C::DisplayInfo(_)
        | C::CursorRegistered(_)
        | C::ObscureCursor(_)
        | C::ColorSpace(_)
        | C::GetProperty(_) => Outcome::Answered,
        C::Coalesce(_)
        | C::DisableUpdate(_)
        | C::ReenableUpdate(_)
        | C::HotKey(_)
        | C::SetHotKeyEnabled(_)
        | C::SetHotKey(_)
        | C::RemoveHotKey(_)
        | C::SetCursor(_)
        | C::Spinning(_)
        | C::SetProperty(_)
        | C::ShowHide(_)
        | C::CompleteService(_)
        | C::Dequeue(_) => Outcome::Stored,
        C::Spaces(_) | C::SpacesForWindows(_) | C::SessionDictionary(_) => Outcome::Answered,
        C::EventStream(_) => Outcome::Answered,
        C::EnsureSpace(_)
        | C::InterruptMenuBar(_)
        | C::DisplayService(_)
        | C::DisplayDataPort(_)
        | C::RefreshTiming(_)
        | C::WaitCursor(_)
        | C::ShowCursor(_)
        | C::Accelerator(_)
        | C::PressureConfiguration(_)
        | C::TrackingForceConfig(_) => Outcome::Provisional,
        C::ReserveRegions(_) | C::BackgroundMask(_) => Outcome::Answered,
        C::AddRegion(_)
        | C::RegionEventMask(_)
        | C::RegionClipped(_)
        | C::RegionShape(_)
        | C::RemoveRegion(_)
        | C::TrackingEnabled(_)
        | C::KeyTable(_)
        | C::AuxConnection(_)
        | C::RegisterKey(_)
        | C::HotKeyMode(_)
        | C::EventCapture(_)
        | C::RegisterCursor(_) => Outcome::Stored,
        C::ExitKeyMode(_) => Outcome::Provisional,
        C::CursorScale(_) => Outcome::Answered,
    }
}

/// The answer to a request that is refused for a limit or an argument: the status reply `kCGErrorFailure`, nothing changed.
pub(super) fn refuse<R: RequestMessage>() -> Answer {
    reply(status_reply(R::ID, ReturnCode::CG_FAILURE))
}

/// The answer for a display that does not exist: the status that the routines about a display's Spaces have for it. Which one
/// Apple's server has is not known.
pub(super) fn unknown_display<R: RequestMessage>() -> Vec<u8> {
    status_reply(R::ID, ReturnCode::CG_ILLEGAL_ARGUMENT)
}
