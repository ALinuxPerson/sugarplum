//! Apple's connection-level routines (event coalescing, update batching, hot keys, connection properties, cursors,
//! show and hide requests, color spaces, the display-changed seed), answered from or stored in the server's state.

mod color_spaces;
mod cursors;
mod displays;
mod helpers;
mod hot_keys;
mod key_focus;
mod structural_regions;

use sugarplum_ipc::ServerMessage;
use sugarplum_models::{Desktop, DesktopRect, PortHandle, ReturnCode, WindowId, WindowTags};
use sugarplum_skylight_protocol::connection::{
    AcceleratorForDisplayNumber, AcceleratorForDisplayNumberReply, AcceleratorId, AppShowHideOp,
    CoalesceEventsInMask, CompleteServiceReq, ConnectionCall, ConnectionSetSpinning,
    CopySessionClientDictionary, CopySpaces, CopySpacesForWindows, DequeueHideOrShowServiceReq,
    DisableUpdateForConnection, DisplayChangedSeedCheckValidity, DisplayGetRefreshTiming,
    EnsureSpaceSwitchToActiveProcess, ExitSpecialKeyMode, ForceWaitCursorActive,
    GetConnectionProperty, GetCursorScale, GetCursorScaleReply, GetOnScreenWindowCount,
    GetPortStreamOutofline, GetRealtimeDisplayDataShmemPort, GetRealtimeDisplayDataShmemPortReply,
    GetWindowListWithTags, GetWindowListWithTagsReply, InterruptMenuBarReveal, IsCursorRegistered,
    IsSymbolicHotKeyEnabled, MAX_LISTED_WINDOWS, ObscureCursor, ReenableUpdateForConnectionSync,
    ServiceRequestId, SetAuxConn, SetBackgroundEventMaskAndShape, SetConnectionProperty,
    SetEventCapture, SetGlobalHotKeyOperatingMode, SetKeyTranslationTable,
    SetPressureConfigurationOverride, SetRegisteredCursor, ShowCursor,
    StructuralRegionSetClippedByWindow, StructuralRegionSetEventMask, StructuralRegionSetShape,
    TrackingRegionSetIsEnabled, session_dictionary,
};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::replies::{ArrayReply, WordsReply};
use sugarplum_skylight_protocol::shmem::Page;

use crate::limits::{
    MAX_CONNECTION_PROPERTIES, MAX_CONNECTION_PROPERTY_BYTES, MAX_KEY_TABLE_BYTES,
    MAX_SERVICE_REQUESTS_PER_TARGET, MAX_STREAM_REPLY_BYTES,
};
use crate::skylight::connection::helpers::space_ids;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome, run};
use crate::{BackgroundRegion, Backings, ServiceRequest, Window};

pub(super) fn connection_call<B: Backings>(
    call: ConnectionCall,
    cx: &mut Cx<'_, B>,
) -> Option<Vec<u8>> {
    use ConnectionCall as C;
    match call {
        // These need no connection of the sender's, so their handlers do not ask for one with [`Cx::app`]. Most are served on
        // the session port, which a process also uses on a socket that has no connection yet.
        C::ColorSpace(request) => run(request, cx),
        C::RegisterColorSpace(request) => run(request, cx),
        C::SetHotKeyEnabled(request) => run(request, cx),
        C::HotKeyEnabled(request) => run(request, cx),
        C::ShowCursor(request) => run(request, cx),
        C::ObscureCursor(request) => run(request, cx),
        C::Accelerator(request) => run(request, cx),
        C::DisplayService(request) => run(request, cx),
        C::OnScreenCount(request) => run(request, cx),
        C::WindowList(request) => run(request, cx),
        C::HotKeyRepresentation(request) => run(request, cx),
        C::HotKeyValue(request) => run(request, cx),
        C::HotKeyValues(request) => run(request, cx),
        C::Spaces(request) => run(request, cx),
        C::SpacesForWindows(request) => run(request, cx),
        C::SessionDictionary(request) => run(request, cx),
        // The handlers of all the others begin with [`Cx::app`].
        C::Coalesce(request) => run(request, cx),
        C::DisableUpdate(request) => run(request, cx),
        C::ReenableUpdate(request) => run(request, cx),
        C::HotKey(request) => run(request, cx),
        C::SetHotKey(request) => run(request, cx),
        C::RemoveHotKey(request) => run(request, cx),
        C::WaitCursor(request) => run(request, cx),
        C::Spinning(request) => run(request, cx),
        C::PressureConfiguration(request) => run(request, cx),
        C::SeedValid(request) => run(request, cx),
        C::CompleteService(request) => run(request, cx),
        C::ShowHide(request) => run(request, cx),
        C::KeyFocus(request) => run(request, cx),
        C::StealKeyFocus(request) => run(request, cx),
        C::ReleaseKeyFocus(request) => run(request, cx),
        C::InterruptMenuBar(request) => run(request, cx),
        C::EnsureSpace(request) => run(request, cx),
        C::Dequeue(request) => run(request, cx),
        C::CursorRegistered(request) => run(request, cx),
        C::RegisterCursor(request) => run(request, cx),
        C::SetCursor(request) => run(request, cx),
        C::GetProperty(request) => run(request, cx),
        C::EventStream(request) => run(request, cx),
        C::DisplayDataPort(request) => run(request, cx),
        C::RefreshTiming(request) => run(request, cx),
        C::PresetCount(request) => run(request, cx),
        C::ThermallyLimited(request) => run(request, cx),
        C::DisplayInfo(request) => run(request, cx),
        C::ReserveRegions(request) => run(request, cx),
        C::AddRegion(request) => run(request, cx),
        C::RegionEventMask(request) => run(request, cx),
        C::RegionClipped(request) => run(request, cx),
        C::RegionShape(request) => run(request, cx),
        C::RemoveRegion(request) => run(request, cx),
        C::TrackingForceConfig(request) => run(request, cx),
        C::TrackingEnabled(request) => run(request, cx),
        C::KeyTable(request) => run(request, cx),
        C::BackgroundMask(request) => run(request, cx),
        C::SetProperty(request) => run(request, cx),
        C::AuxConnection(request) => run(request, cx),
        C::RegisterKey(request) => run(request, cx),
        C::HotKeyMode(request) => run(request, cx),
        C::ExitKeyMode(request) => run(request, cx),
        C::EventCapture(request) => run(request, cx),
        C::CursorScale(request) => run(request, cx),
    }
}

impl Handler for IsSymbolicHotKeyEnabled {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let enabled = cx.server.symbolic_hot_key_enabled(self.hot_key);
        Ok(WordsReply::new([u32::from(enabled)]))
    }
}

/// No connection can hide the cursor, so there is no hide to undo.
impl Handler for ShowCursor {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(
            cid = self.cid.0,
            force = self.force,
            "ShowCursor: not acted on"
        );
        Ok(())
    }
}

impl Handler for ObscureCursor {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let pid = cx.server.pid_of(self.cid);
        let pid = pid.ok_or(ReturnCode::CG_ILLEGAL_ARGUMENT)?;
        let hidden = cx.server.obscure_cursor(pid);
        tracing::debug!(pid = pid.0, hidden, "ObscureCursor");
        cx.fx.redraw |= hidden;
        Ok(())
    }
}

/// No display has an accelerator. Its id is the unit, as in every recorded reply.
impl Handler for AcceleratorForDisplayNumber {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(AcceleratorForDisplayNumberReply {
            id: AcceleratorId(self.unit.0),
        })
    }
}

/// Any client may ask about any connection; 0 is all of them.
impl Handler for GetOnScreenWindowCount {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let count = cx.server.windows_by_order(self.cid, true).count();
        Ok(WordsReply::new([count as u32]))
    }
}

/// The windows, front to back, whose tags match.
impl Handler for GetWindowListWithTags {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let (any_set, any_clear) = (self.any_set, self.any_clear);
        let windows = cx
            .server
            .windows_by_order(self.cid, self.on_screen)
            // An empty mask takes every window.
            .filter(|win| {
                (any_set == WindowTags::default() || win.tags().intersects(any_set))
                    && (any_clear == WindowTags::default() || !win.tags().contains(any_clear))
            })
            .take(self.max.min(MAX_LISTED_WINDOWS) as usize)
            .map(Window::wid)
            .collect();
        Ok(GetWindowListWithTagsReply { windows })
    }
}

impl Handler for CopySpaces {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(ArrayReply::new(space_ids(&cx.server.spaces(self.mask))))
    }
}

impl Handler for CopySpacesForWindows {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let spaces = cx.server.spaces_for_windows(self.mask, &self.windows);
        Ok(ArrayReply::new(space_ids(&spaces)))
    }
}

/// The server's own session: its user, and the request's audit session and uid, echoed.
impl Handler for CopySessionClientDictionary {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(ArrayReply::new(session_dictionary(
            &self,
            &cx.server.session_user,
        )))
    }
}

impl Handler for CoalesceEventsInMask {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?.coalesce_mask = self.mask;
        Ok(())
    }
}

impl Handler for DisableUpdateForConnection {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.app()?;
        app.updates_disabled = app.updates_disabled.saturating_add(1);
        Ok(())
    }
}

/// The client's thread, the main thread of an app, waits until the semaphore it sent is signalled, or for a second. Apple's
/// server signals once the re-enabled update has, as far as we can tell, been shown. Ours does not hold updates back, so
/// there is nothing to wait for and the relay is told at once. Once updates are held back, this must move to after the frame
/// that shows them.
impl Handler for ReenableUpdateForConnectionSync {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.app()?;
        app.updates_disabled = app.updates_disabled.saturating_sub(1);
        if self.semaphore != PortHandle::NULL {
            cx.fx.send(
                cx.client,
                ServerMessage::MachSignal {
                    port: self.semaphore,
                },
            );
        }
        Ok(())
    }
}

/// The compositor draws the cursor, and has no wait cursor.
impl Handler for ForceWaitCursorActive {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        tracing::debug!(active = self.active, "ForceWaitCursorActive: not acted on");
        Ok(())
    }
}

impl Handler for ConnectionSetSpinning {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?.spinning = self.spinning;
        Ok(())
    }
}

/// There is no trackpad with pressure sensing.
impl Handler for SetPressureConfigurationOverride {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        tracing::debug!(
            bytes = self.configuration.byte_len(),
            "SetPressureConfigurationOverride: not acted on"
        );
        if self.reserved != 0 {
            return Err(ReturnCode::CG_ILLEGAL_ARGUMENT);
        }
        Ok(())
    }
}

impl Handler for DisplayChangedSeedCheckValidity {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let config = cx.server.display();
        let seeds = cx.server.display_description.seeds(config);
        Ok(self.seed == seeds.changed)
    }
}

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
impl Handler for AppShowHideOp {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let psn = self.psn;
        // The target gets another operation than the one asked for: 7 arrived as 3 (6 samples) and 2 as 2 (4). What the
        // numbers mean, and how Big Sur derives one from the other, is not known.
        let op = match self.op {
            7 => 3,
            2 => 2,
            unrecorded => {
                tracing::debug!(op = unrecorded, psn = %psn, "show or hide operation in no recording passed on as it is");
                unrecorded
            }
        };
        // A request for a psn with no application is refused, not queued; so is one for a target whose queue is full.
        let target = cx.server.connections.application(psn);
        let queued = target
            .and_then(|(target, _)| cx.server.connections.app_mut(target))
            .is_some_and(|target| {
                if target.service_requests.len() >= MAX_SERVICE_REQUESTS_PER_TARGET {
                    return false;
                }
                let id = cx.server.next_service_request;
                cx.server.next_service_request = ServiceRequestId(id.0.wrapping_add(1));
                target
                    .service_requests
                    .push_back(ServiceRequest { id, op, psn });
                true
            });
        if !queued {
            peer_warn!(cx.server, cx.client, "show or hide request refused", op = self.op, psn = %psn, "AppShowHideOp refused: no application for the process or its queue is full");
        }
        Ok(())
    }
}

/// The menu bar never hides, so no animation reveals it that could be interrupted.
impl Handler for InterruptMenuBarReveal {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        tracing::debug!("InterruptMenuBarReveal: nothing to interrupt");
        Ok(())
    }
}

/// Provisional: nothing is known of what it does beyond the name.
impl Handler for EnsureSpaceSwitchToActiveProcess {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        Ok(())
    }
}

/// Take the oldest show or hide request. Empty queue: the recordings only show a request being there, so the answer for none is
/// zeros.
impl Handler for DequeueHideOrShowServiceReq {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let next = cx.app()?.service_requests.pop_front();
        Ok(WordsReply::new(next.map_or([0; 4], |next| {
            [next.op, next.id.0, next.psn.high, next.psn.low]
        })))
    }
}

impl Handler for IsCursorRegistered {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        Ok(cx.server.knows_cursor(cx.client, &self.name))
    }
}

impl Handler for SetRegisteredCursor {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?.current_cursor = Some(self.name);
        Ok(())
    }
}

/// The connection named is the sender's own.
impl Handler for GetConnectionProperty {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let client = cx.client;
        let app = cx.app()?;
        if self.cid != client {
            return Err(ReturnCode::CG_FAILURE);
        }
        let value = app.properties.get(&self.name).cloned();
        Ok(ArrayReply::new(value.unwrap_or_default()))
    }
}

/// The client was woken for what is queued: hand it up to a reply's worth. It is woken again at once for what stays, and not
/// otherwise, so a client that fetches with nothing queued clears its wakeup.
impl Handler for GetPortStreamOutofline {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.server.connections.app_mut(cx.client);
        let app = app.ok_or(MigError::BadArguments)?;
        let (stream, records) = app.events.take(MAX_STREAM_REPLY_BYTES);
        app.events.wake_pending = !app.events.is_empty();
        // One line per fetch, which the apple-skylight runner counts.
        tracing::debug!(
            "mach event stream pid={} cid={} records={} bytes={} left={}",
            cx.pid.0,
            cx.client.0,
            records,
            stream.len(),
            app.events.wake_pending
        );
        if app.events.wake_pending {
            tracing::debug!("mach event wake pid={} cid={}", cx.pid.0, cx.client.0);
            cx.fx.send(
                cx.client,
                ServerMessage::MachWake {
                    port: app.event_port,
                },
            );
        }
        Ok(ArrayReply::new(stream))
    }
}

/// The process's page of realtime display data.
impl Handler for GetRealtimeDisplayDataShmemPort {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let page = cx
            .server
            .page(cx.client, cx.pid, Page::RealtimeDisplayData, cx.fx)
            .ok_or(MigError::BadArguments)?;
        Ok(GetRealtimeDisplayDataShmemPortReply { page })
    }
}

/// Recorded constant, 56 of 56.
impl Handler for DisplayGetRefreshTiming {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        Ok(WordsReply::new([0, 0, 0x01fc_a055, 0]))
    }
}

impl Handler for StructuralRegionSetEventMask {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        cx.server.structural_change(cx.client, self.id, |region| {
            region.event_mask = self.mask;
        });
        Ok(())
    }
}

impl Handler for StructuralRegionSetClippedByWindow {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        cx.server.structural_change(cx.client, self.id, |region| {
            region.clipped_by = self.window;
        });
        Ok(())
    }
}

impl Handler for StructuralRegionSetShape {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        cx.server.structural_change(cx.client, self.id, |region| {
            region.shape = self.shape;
        });
        Ok(())
    }
}

impl Handler for TrackingRegionSetIsEnabled {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        cx.server.structural_change(cx.client, self.id, |region| {
            region.enabled = self.enabled;
        });
        Ok(())
    }
}

/// The keyboard layout every client's key events are translated with.
impl Handler for SetKeyTranslationTable {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        if self.table.len() > MAX_KEY_TABLE_BYTES {
            return Err(ReturnCode::CG_FAILURE);
        }
        if let Err(error) = cx.server.key_translation.set_table(&self.table) {
            peer_warn!(
                cx.server,
                cx.client,
                "key translation table unusable",
                cid = cx.client.0,
                bytes = self.table.len(),
                %error,
                "SetKeyTranslationTable: the table cannot be read, so the session has none"
            );
        }
        // What the layout has on its keys, not what anyone types. The VM harness reads this line, also for a table that was
        // empty or unusable, so that it does not take an earlier one for the app's.
        tracing::debug!(
            pid = cx.pid.0,
            letters = %cx.server.key_translation.top_row(),
            "key translation layout"
        );
        Ok(())
    }
}

/// The mask, and the shape if the request sets one. No shape is the whole screen, and an empty one is no area.
impl Handler for SetBackgroundEventMaskAndShape {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let region = self.sets_shape.then(|| {
            if self.shape.is_null() {
                return BackgroundRegion::Screen;
            }
            // The recorded shapes fit the 1280x800 display, which does not establish their unit. They are read as desktop
            // points.
            let boxes = self.shape.cast_unit::<Desktop>().boxes();
            BackgroundRegion::Rects(boxes.into_iter().map(DesktopRect::from_box).collect())
        });
        cx.server
            .set_background(cx.client, self.mask, region, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

/// On the sender's own connection.
impl Handler for SetConnectionProperty {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let client = cx.client;
        let app = cx.app()?;
        if self.cid != client
            || self.plist.len() > MAX_CONNECTION_PROPERTY_BYTES
            || (!app.properties.contains_key(&self.key)
                && app.properties.len() >= MAX_CONNECTION_PROPERTIES)
        {
            return Err(ReturnCode::CG_FAILURE);
        }
        app.properties.insert(self.key, self.plist);
        Ok(())
    }
}

/// Another connection is part of the sender's application, such as Dock's second one.
impl Handler for SetAuxConn {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let Self { psn, cid } = self;
        if cx.server.connections.application(psn).is_none() {
            return Err(ReturnCode::PROC_NOT_FOUND);
        }
        if cx.server.application_of(cx.client) != Some(psn) {
            return Err(ReturnCode::CG_INVALID_CONNECTION);
        }
        let aux = cx.server.connections.app_mut(cid);
        let aux = aux.ok_or(ReturnCode::CG_INVALID_CONNECTION)?;
        if aux.psn().is_some_and(|other| other != psn) {
            return Err(ReturnCode::CG_INVALID_OPERATION);
        }
        aux.auxiliary_of = Some(psn);
        Ok(())
    }
}

impl Handler for SetGlobalHotKeyOperatingMode {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?.hot_key_mode = self.mode;
        Ok(())
    }
}

/// No special key is ever pressed, so none has a mode to leave.
impl Handler for ExitSpecialKeyMode {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        tracing::debug!(key = self.key.0, "ExitSpecialKeyMode: not acted on");
        Ok(())
    }
}

/// Kept on the connection.
impl Handler for SetEventCapture {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        /// Apple's status while another connection has all events to itself.
        const CAPTURED: ReturnCode = ReturnCode(1014);

        cx.app()?;
        if self.wid != WindowId::NONE && cx.server.find_window(self.wid).is_none() {
            return Err(ReturnCode::CG_ILLEGAL_ARGUMENT);
        }
        let capture = (!self.mask.is_empty()).then_some(self);
        if capture.is_some() && cx.server.connections.events_are_captured_from(cx.client) {
            return Err(CAPTURED);
        }
        cx.app()?.event_capture = capture;
        tracing::debug!(cid = cx.client.0, request = ?self, "event capture kept, not acted on");
        Ok(())
    }
}

/// The compositor draws the cursor at one size.
impl Handler for GetCursorScale {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        Ok(GetCursorScaleReply { scale: 1.0 })
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{ConnectionId, Pid, PortKind, SymbolicHotKey};
    use sugarplum_skylight_protocol::routine::RequestMessage;

    use super::*;
    use crate::skylight::request::tests::{call, code, retcode, sender, server};

    #[test]
    fn a_sender_without_a_connection_is_refused_all_but_the_routines_that_need_none() {
        let mut server = server();
        let client = server.connect().unwrap();
        // Its process is known, which the check before the handlers asks for.
        assert!(server.register(client, Pid(700)));
        let mut status = |port, request: Vec<u8>| {
            let answer = call(&mut server, client, sender(700, 1), port, &request);
            retcode(&answer)
        };
        let refused = code(MigError::BadArguments);
        let stored = ConnectionSetSpinning { spinning: true };
        assert_eq!(status(PortKind::Connection, stored.encode()), refused);
        // Nothing of the connection is in this answer.
        let scale = GetCursorScale.encode();
        assert_eq!(status(PortKind::Connection, scale), refused);

        let cid = ConnectionId(0);
        let count = GetOnScreenWindowCount { cid }.encode();
        assert_eq!(status(PortKind::Connection, count), 0);
        let hot_key = SymbolicHotKey(0xa4);
        let enabled = IsSymbolicHotKeyEnabled { hot_key }.encode();
        assert_eq!(status(PortKind::Session, enabled), 0);
    }
}
