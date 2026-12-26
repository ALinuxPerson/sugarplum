//! Apple's connection-level routines (event coalescing, update batching, hot keys, connection properties, cursors,
//! show and hide requests, color spaces, the display-changed seed), answered from or stored in the server's state.

mod color_spaces;
mod cursors;
mod displays;
mod hot_keys;
mod key_focus;
mod state;
mod structural_regions;

use sugarplum_mig::connection::{
    AcceleratorId, AppShowHideOp, CoalesceEventsInMask, CompleteServiceReq, ConnectionCall,
    ConnectionSetSpinning, CopySessionClientDictionary, CopySpaces, CopySpacesForWindows,
    DequeueHideOrShowServiceReq, DisableUpdateForConnection, DisplayChangedSeedCheckValidity,
    DisplayGetRefreshTiming, EnsureSpaceSwitchToActiveProcess, ExitSpecialKeyMode,
    ForceWaitCursorActive, GetConnectionProperty, GetCursorScaleReply, GetOnScreenWindowCount,
    GetPortStreamOutofline, GetWindowListWithTags, GetWindowListWithTagsReply,
    InterruptMenuBarReveal, IsCursorRegistered, IsSymbolicHotKeyEnabled, MAX_LISTED_WINDOWS,
    ObscureCursor, ReenableUpdateForConnectionSync, ServiceRequestId, SetAuxConn,
    SetBackgroundEventMaskAndShape, SetConnectionProperty, SetEventCapture,
    SetGlobalHotKeyOperatingMode, SetKeyTranslationTable, SetPressureConfigurationOverride,
    SetRegisteredCursor, ShowCursor, StructuralRegionSetClippedByWindow,
    StructuralRegionSetEventMask, StructuralRegionSetShape, TrackingRegionSetIsEnabled,
    accelerator_reply, array_reply, bool_reply, display_data_port_reply, session_dictionary,
};
use sugarplum_mig::message::{MigError, status_reply};
use sugarplum_mig::routine::{ReplyMessage, RequestMessage};
use sugarplum_mig::shmem::Page;
use sugarplum_mig::window::done;
use sugarplum_models::{
    ConnectionId, Desktop, DesktopRect, Pid, PortHandle, ReturnCode, SpaceId, WindowId, WindowTags,
};
use sugarplum_protocol::ServerMessage;
use sugarplum_windowserver_base::{Backings, Window};

use crate::limits::{
    MAX_CONNECTION_PROPERTIES, MAX_CONNECTION_PROPERTY_BYTES, MAX_KEY_TABLE_BYTES,
    MAX_SERVICE_REQUESTS_PER_TARGET, MAX_STREAM_REPLY_BYTES,
};
use crate::request::{Answer, Outcome, reply, words};
use crate::{Delivery, MachWindowServer, Outgoing};

pub(crate) use color_spaces::ColorSpaces;
pub(crate) use state::Clients;
pub use state::{Application, MachConnection, ServiceRequest};
pub use structural_regions::StructuralRegion;

pub(super) const fn outcome(call: &ConnectionCall) -> Outcome {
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

impl<B: Backings> MachWindowServer<B> {
    pub(super) fn connection_call(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        call: ConnectionCall,
        fx: &mut Outgoing,
    ) -> Answer {
        use ConnectionCall as C;
        if let Some(answer) = self.session_call(client, &call, fx) {
            return answer;
        }
        let Some(mach) = self.clients.mach_mut(client) else {
            return Err(MigError::BadArguments);
        };
        match call {
            C::Coalesce(request) => {
                mach.coalesce_mask = request.mask;
                reply(done::<CoalesceEventsInMask>())
            }
            C::DisableUpdate(_) => {
                mach.updates_disabled = mach.updates_disabled.saturating_add(1);
                reply(done::<DisableUpdateForConnection>())
            }
            C::ReenableUpdate(request) => reenable_update(mach, client, pid, request, fx),
            C::HotKey(request) => hot_keys::set_hot_key(mach, request),
            C::SetHotKey(request) => hot_keys::set_own_hot_key(mach, request),
            C::RemoveHotKey(request) => hot_keys::remove_own_hot_key(mach, request),
            // The compositor draws the cursor, and has no wait cursor.
            C::WaitCursor(request) => {
                tracing::debug!(
                    active = request.active,
                    "ForceWaitCursorActive: not acted on"
                );
                reply(done::<ForceWaitCursorActive>())
            }
            C::Spinning(request) => {
                mach.spinning = request.spinning;
                reply(done::<ConnectionSetSpinning>())
            }
            // There is no trackpad with pressure sensing.
            C::PressureConfiguration(request) => {
                tracing::debug!(
                    bytes = request.configuration.byte_len(),
                    "SetPressureConfigurationOverride: not acted on"
                );
                let code = if request.reserved == 0 {
                    ReturnCode::SUCCESS
                } else {
                    ReturnCode::CG_ILLEGAL_ARGUMENT
                };
                reply(status_reply(SetPressureConfigurationOverride::ID, code))
            }
            C::SeedValid(request) => {
                let seeds = self.display_description.seeds(self.server.display());
                reply(bool_reply::<DisplayChangedSeedCheckValidity>(
                    request.seed == seeds.changed,
                ))
            }
            C::CompleteService(request) => {
                // Dequeueing took it off the queue already: completing is the client's acknowledgement.
                let _ = request.id;
                reply(done::<CompleteServiceReq>())
            }
            C::ShowHide(request) => self.show_or_hide(client, &request),
            C::KeyFocus(_) => self.key_focus_process(),
            C::StealKeyFocus(request) => reply(self.steal_key_focus(client, request, fx)),
            C::ReleaseKeyFocus(request) => reply(self.release_key_focus(client, request, fx)),
            // The menu bar never hides, so no animation reveals it that could be interrupted.
            C::InterruptMenuBar(_) => {
                tracing::debug!("InterruptMenuBarReveal: nothing to interrupt");
                reply(done::<InterruptMenuBarReveal>())
            }
            // Provisional: nothing is known of what it does beyond the name.
            C::EnsureSpace(_) => reply(done::<EnsureSpaceSwitchToActiveProcess>()),
            C::Dequeue(_) => dequeue_service_request(mach),
            C::CursorRegistered(request) => {
                let registered = self.knows_cursor(client, &request.name);
                reply(bool_reply::<IsCursorRegistered>(registered))
            }
            C::RegisterCursor(request) => reply(self.register_cursor(client, request)),
            C::SetCursor(request) => {
                mach.current_cursor = Some(request.name);
                reply(done::<SetRegisteredCursor>())
            }
            C::GetProperty(request) => connection_property(mach, client, &request),
            C::EventStream(_) => fetch_events(mach, client, pid, fx),
            C::DisplayDataPort(_) => self.display_data_port(client, pid, fx),
            // Recorded constant, 56 of 56.
            C::RefreshTiming(_) => words::<DisplayGetRefreshTiming, _>([0, 0, 0x01fc_a055, 0]),
            C::PresetCount(request) => reply(self.display_preset_count(request)),
            C::ThermallyLimited(request) => reply(self.display_is_thermally_limited(request)),
            C::DisplayInfo(request) => reply(self.display_info(request)),
            C::ReserveRegions(request) => self.reserve_structural_ids(client, &request),
            C::AddRegion(request) => self.add_structural_region(client, pid, request),
            C::RegionEventMask(request) => {
                self.structural_change(client, request.id, |region| {
                    region.event_mask = request.mask
                });
                reply(done::<StructuralRegionSetEventMask>())
            }
            C::RegionClipped(request) => {
                self.structural_change(client, request.id, |region| {
                    region.clipped_by = request.window
                });
                reply(done::<StructuralRegionSetClippedByWindow>())
            }
            C::RegionShape(request) => {
                self.structural_change(client, request.id, |region| {
                    region.shape = request.shape;
                });
                reply(done::<StructuralRegionSetShape>())
            }
            C::RemoveRegion(request) => self.remove_structural_region(client, request.id),
            C::TrackingForceConfig(request) => reply(self.set_force_config(pid, &request)),
            C::TrackingEnabled(request) => {
                self.structural_change(client, request.id, |region| {
                    region.enabled = request.enabled
                });
                reply(done::<TrackingRegionSetIsEnabled>())
            }
            C::KeyTable(request) => self.set_key_table(client, pid, &request.table),
            C::BackgroundMask(request) => self.set_background_shape(client, request, fx),
            // Answered above, before the connection is looked up.
            C::Spaces(_)
            | C::SpacesForWindows(_)
            | C::SessionDictionary(_)
            | C::ColorSpace(_)
            | C::RegisterColorSpace(_)
            | C::HotKeyEnabled(_)
            | C::SetHotKeyEnabled(_)
            | C::HotKeyRepresentation(_)
            | C::HotKeyValue(_)
            | C::HotKeyValues(_)
            | C::WindowList(_)
            | C::OnScreenCount(_)
            | C::ShowCursor(_)
            | C::ObscureCursor(_)
            | C::DisplayService(_)
            | C::Accelerator(_) => Err(MigError::BadArguments),
            C::SetProperty(request) => set_connection_property(mach, client, request),
            C::AuxConnection(request) => reply(self.set_aux_connection(client, request)),
            C::RegisterKey(request) => reply(self.register_for_key(client, request)),
            C::HotKeyMode(request) => {
                mach.hot_key_mode = request.mode;
                reply(done::<SetGlobalHotKeyOperatingMode>())
            }
            // No special key is ever pressed, so none has a mode to leave.
            C::ExitKeyMode(request) => {
                tracing::debug!(key = request.key.0, "ExitSpecialKeyMode: not acted on");
                reply(done::<ExitSpecialKeyMode>())
            }
            C::EventCapture(request) => reply(self.set_event_capture(client, request)),
            // The compositor draws the cursor at one size.
            C::CursorScale(_) => reply(ReplyMessage::encode(&GetCursorScaleReply { scale: 1.0 })),
        }
    }

    /// Answer a routine that needs no connection of the sender's, or `None` for one that does.
    ///
    /// The session port (`CopyColorSpace`, `RegisterColorSpace`, `IsSymbolicHotKeyEnabled`,
    /// `SetSymbolicHotKeyEnabled`, `GetSymbolicHotKeyRepresentation`, `GetSymbolicHotKeyValue`, `GetSymbolicHotKeyValuesAndStates`,
    /// `ShowCursor`, `ObscureCursor`, `AcceleratorForDisplayNumber`, `ServiceForDisplayNumber`) is also served on
    /// sockets that have no connection yet.
    fn session_call(
        &mut self,
        client: ConnectionId,
        call: &ConnectionCall,
        fx: &mut Outgoing,
    ) -> Option<Answer> {
        use ConnectionCall as C;
        let ids = |ids: Vec<SpaceId>| ids.iter().flat_map(|id| id.0.to_le_bytes()).collect();
        Some(match call {
            C::ColorSpace(request) => self.color_space(request.id),
            C::RegisterColorSpace(request) => {
                reply(self.register_color_space(client, &request.color_space))
            }
            C::SetHotKeyEnabled(request) => reply(self.set_symbolic_hot_key_enabled(*request)),
            C::HotKeyEnabled(request) => {
                let enabled = self.symbolic_hot_key_enabled(request.hot_key);
                words::<IsSymbolicHotKeyEnabled, _>([u32::from(enabled)])
            }
            // No connection can hide the cursor, so there is no hide to undo.
            C::ShowCursor(request) => {
                tracing::debug!(
                    cid = request.cid.0,
                    force = request.force,
                    "ShowCursor: not acted on"
                );
                reply(done::<ShowCursor>())
            }
            C::ObscureCursor(request) => {
                let Some(pid) = self.server.pid_of(request.cid) else {
                    let code = ReturnCode::CG_ILLEGAL_ARGUMENT;
                    return Some(reply(status_reply(ObscureCursor::ID, code)));
                };
                let hidden = self.server.obscure_cursor(pid);
                tracing::debug!(pid = pid.0, hidden, "ObscureCursor");
                fx.redraw |= hidden;
                reply(done::<ObscureCursor>())
            }
            // No display has an accelerator. Its id is the unit, as in every recorded reply.
            C::Accelerator(request) => reply(accelerator_reply(AcceleratorId(request.unit.0))),
            C::DisplayService(request) => reply(self.display_service(*request)),
            // Any client may ask about any connection; 0 is all of them.
            C::OnScreenCount(request) => {
                let count = self.windows_by_order(request.cid, true).count();
                words::<GetOnScreenWindowCount, _>([count as u32])
            }
            C::WindowList(request) => self.window_list_with_tags(request),
            C::HotKeyRepresentation(request) => {
                reply(self.hot_key_representation(client, request.hot_key))
            }
            C::HotKeyValue(request) => reply(self.hot_key_value(client, request.hot_key)),
            C::HotKeyValues(request) => reply(self.hot_key_values(client, request)),
            // The Spaces model's own functions, which the socket path's Spaces requests (`List`, `ForWindows`) reach.
            C::Spaces(request) => reply(array_reply::<CopySpaces>(ids(self
                .server
                .spaces(request.mask)))),
            C::SpacesForWindows(request) => reply(array_reply::<CopySpacesForWindows>(ids(self
                .server
                .spaces_for_windows(request.mask, &request.windows)))),
            // The server's own session: its user, and the request's audit session and uid, echoed.
            C::SessionDictionary(request) => reply(array_reply::<CopySessionClientDictionary>(
                session_dictionary(request, &self.session_user),
            )),
            _ => return None,
        })
    }

    /// `SetAuxConn`: another connection is part of the sender's application, such as Dock's second one.
    fn set_aux_connection(&mut self, client: ConnectionId, request: SetAuxConn) -> Vec<u8> {
        let refuse = |code| status_reply(SetAuxConn::ID, code);
        let SetAuxConn { psn, cid } = request;
        if self.clients.application(psn).is_none() {
            return refuse(ReturnCode::PROC_NOT_FOUND);
        }
        if self.clients.mach(client).and_then(MachConnection::psn) != Some(psn) {
            return refuse(ReturnCode::CG_INVALID_CONNECTION);
        }
        let Some(aux) = self.clients.mach_mut(cid) else {
            return refuse(ReturnCode::CG_INVALID_CONNECTION);
        };
        if aux.psn().is_some_and(|other| other != psn) {
            return refuse(ReturnCode::CG_INVALID_OPERATION);
        }
        aux.auxiliary_of = Some(psn);
        done::<SetAuxConn>()
    }

    /// `SetEventCapture`: kept on the connection.
    fn set_event_capture(&mut self, client: ConnectionId, request: SetEventCapture) -> Vec<u8> {
        /// Apple's status while another connection has all events to itself.
        const CAPTURED: ReturnCode = ReturnCode(1014);

        let refuse = |code| status_reply(SetEventCapture::ID, code);
        if request.wid != WindowId::NONE && self.server.find_window(request.wid).is_none() {
            return refuse(ReturnCode::CG_ILLEGAL_ARGUMENT);
        }
        let capture = (!request.mask.is_empty()).then_some(request);
        if capture.is_some() && self.clients.events_are_captured_from(client) {
            return refuse(CAPTURED);
        }
        if let Some(mach) = self.clients.mach_mut(client) {
            mach.event_capture = capture;
        }
        tracing::debug!(cid = client.0, ?request, "event capture kept, not acted on");
        done::<SetEventCapture>()
    }

    /// `GetWindowListWithTags`: the windows, front to back, whose tags match.
    fn window_list_with_tags(&self, request: &GetWindowListWithTags) -> Answer {
        let (any_set, any_clear) = (request.any_set, request.any_clear);
        let windows = self
            .windows_by_order(request.cid, request.on_screen)
            // An empty mask takes every window.
            .filter(|win| {
                (any_set == WindowTags::default() || win.tags().intersects(any_set))
                    && (any_clear == WindowTags::default() || !win.tags().contains(any_clear))
            })
            .take(request.max.min(MAX_LISTED_WINDOWS) as usize)
            .map(Window::wid)
            .collect();
        reply(ReplyMessage::encode(&GetWindowListWithTagsReply {
            windows,
        }))
    }

    /// `AppShowHideOp`: queue a show or hide request for the process it names; the target finds it with
    /// `DequeueHideOrShowServiceReq`. Nothing wakes the target yet: that needs the event path.
    fn show_or_hide(&mut self, client: ConnectionId, request: &AppShowHideOp) -> Answer {
        let psn = request.psn;
        // The target gets another operation than the one asked for: 7 arrived as 3 (6 samples) and 2 as 2 (4). What the
        // numbers mean, and how Big Sur derives one from the other, is not known.
        let op = match request.op {
            7 => 3,
            2 => 2,
            unrecorded => {
                tracing::debug!(op = unrecorded, psn = %psn, "show or hide operation in no recording passed on as it is");
                unrecorded
            }
        };
        // A request for a psn with no application is refused, not queued; so is one for a target whose queue is full.
        let target = self.clients.application(psn).map(|(target, _)| target);
        let queued = target
            .and_then(|target| self.clients.mach_mut(target))
            .is_some_and(|target| {
                if target.service_requests.len() >= MAX_SERVICE_REQUESTS_PER_TARGET {
                    return false;
                }
                let id = self.next_service_request;
                self.next_service_request = ServiceRequestId(id.0.wrapping_add(1));
                target
                    .service_requests
                    .push_back(ServiceRequest { id, op, psn });
                true
            });
        if !queued {
            peer_warn!(self, client, "show or hide request refused", op = request.op, psn = %psn, "AppShowHideOp refused: no application for the process or its queue is full");
        }
        reply(done::<AppShowHideOp>())
    }

    /// `GetRealtimeDisplayDataShmemPort`: the process's page of realtime display data.
    fn display_data_port(&mut self, client: ConnectionId, pid: Pid, fx: &mut Outgoing) -> Answer {
        let page = self.page(client, pid, Page::RealtimeDisplayData, fx);
        page.map_or(Err(MigError::BadArguments), |page| {
            reply(display_data_port_reply(page))
        })
    }

    /// `SetKeyTranslationTable`: the keyboard layout every Mach client's key events are translated with.
    fn set_key_table(&mut self, client: ConnectionId, pid: Pid, table: &[u8]) -> Answer {
        if table.len() > MAX_KEY_TABLE_BYTES {
            return refuse::<SetKeyTranslationTable>();
        }
        if let Err(error) = self.key_translation.set_table(table) {
            peer_warn!(
                self,
                client,
                "key translation table unusable",
                cid = client.0,
                bytes = table.len(),
                %error,
                "SetKeyTranslationTable: the table cannot be read, so the session has none"
            );
        }
        // What the layout has on its keys, not what anyone types. The VM harness reads this line, also for a table that was
        // empty or unusable, so that it does not take an earlier one for the app's.
        tracing::debug!(
            pid = pid.0,
            letters = %self.key_translation.top_row(),
            "key translation layout"
        );
        reply(done::<SetKeyTranslationTable>())
    }

    /// `SetBackgroundEventMaskAndShape`. The overlay's SLSSetBackgroundEventMask and this are one request to the server: the
    /// mask, and a shape (an empty one keeps no area, as the socket path has it).
    fn set_background_shape(
        &mut self,
        client: ConnectionId,
        request: SetBackgroundEventMaskAndShape,
        fx: &mut Outgoing,
    ) -> Answer {
        // The recorded shapes fit the 1280x800 display, which does not establish their unit; the socket path's
        // `BackgroundEvents` carries desktop rectangles, and the overlay sends them, so it is read as desktop points.
        let rects: Vec<_> = request
            .shape
            .cast_unit::<Desktop>()
            .boxes()
            .into_iter()
            .map(DesktopRect::from_box)
            .collect();
        self.change(fx, |server, effects| {
            server.set_background(client, client, request.mask, Some(rects), effects);
        });
        reply(done::<SetBackgroundEventMaskAndShape>())
    }

    /// The windows of the connection `cid`, or all of them for 0, that are ordered in or that are not, front to back.
    fn windows_by_order(
        &self,
        cid: ConnectionId,
        ordered_in: bool,
    ) -> impl Iterator<Item = &Window> {
        self.server
            .windows_front_to_back()
            .into_iter()
            .filter(move |win| cid == ConnectionId(0) || win.owner() == cid)
            .filter(move |win| win.is_ordered_in() == ordered_in)
    }
}

/// The answer to a request that is refused for a limit or an argument: the status reply `kCGErrorFailure`, nothing changed.
fn refuse<R: RequestMessage>() -> Answer {
    reply(status_reply(R::ID, ReturnCode::CG_FAILURE))
}

/// `DequeueHideOrShowServiceReq`: take the oldest show or hide request. Empty queue: the recordings only show a request
/// being there, so the answer for none is zeros.
fn dequeue_service_request(mach: &mut MachConnection) -> Answer {
    let next = mach.service_requests.pop_front();
    words::<DequeueHideOrShowServiceReq, _>(next.map_or([0; 4], |next| {
        [next.op, next.id.0, next.psn.high, next.psn.low]
    }))
}

/// `GetConnectionProperty`. The connection named is the sender's own.
fn connection_property(
    mach: &MachConnection,
    client: ConnectionId,
    request: &GetConnectionProperty,
) -> Answer {
    if request.cid != client {
        return refuse::<GetConnectionProperty>();
    }
    let value = mach
        .properties
        .get(&request.name)
        .cloned()
        .unwrap_or_default();
    reply(array_reply::<GetConnectionProperty>(value))
}

/// `SetConnectionProperty`, on the sender's own connection.
fn set_connection_property(
    mach: &mut MachConnection,
    client: ConnectionId,
    request: SetConnectionProperty,
) -> Answer {
    if request.cid != client
        || request.plist.len() > MAX_CONNECTION_PROPERTY_BYTES
        || (!mach.properties.contains_key(&request.key)
            && mach.properties.len() >= MAX_CONNECTION_PROPERTIES)
    {
        return refuse::<SetConnectionProperty>();
    }
    mach.properties.insert(request.key, request.plist);
    reply(done::<SetConnectionProperty>())
}

/// `ReenableUpdateForConnectionSync`. The client's thread, the main thread of an app, waits until the semaphore it sent is
/// signalled, or for a second. Apple's server signals once the re-enabled update has, as far as we can tell, been shown.
/// Ours does not hold updates back, so there is nothing to wait for and the relay is told at once. Once updates are held
/// back, this must move to after the frame that shows them.
fn reenable_update(
    mach: &mut MachConnection,
    client: ConnectionId,
    pid: Pid,
    request: ReenableUpdateForConnectionSync,
    fx: &mut Outgoing,
) -> Answer {
    mach.updates_disabled = mach.updates_disabled.saturating_sub(1);
    if request.semaphore != PortHandle::NULL {
        fx.deliveries.push(Delivery {
            to: client,
            pid,
            message: ServerMessage::MachSignal {
                port: request.semaphore,
            },
            payload: Vec::new(),
        });
    }
    reply(done::<ReenableUpdateForConnectionSync>())
}

/// `GetPortStreamOutofline`. The client was woken for what is queued: hand it up to a reply's worth. It is woken again at
/// once for what stays, and not otherwise, so a client that fetches with nothing queued clears its wakeup.
fn fetch_events(
    mach: &mut MachConnection,
    client: ConnectionId,
    pid: Pid,
    fx: &mut Outgoing,
) -> Answer {
    let (stream, records) = mach.events.take(MAX_STREAM_REPLY_BYTES);
    mach.events.wake_pending = !mach.events.is_empty();
    // One line per fetch, which the apple-skylight runner counts.
    tracing::debug!(
        "mach event stream pid={} cid={} records={} bytes={} left={}",
        pid.0,
        client.0,
        records,
        stream.len(),
        mach.events.wake_pending
    );
    if mach.events.wake_pending {
        tracing::debug!("mach event wake pid={} cid={}", pid.0, client.0);
        fx.deliveries.push(Delivery {
            to: client,
            pid,
            message: ServerMessage::MachWake {
                port: mach.event_port,
            },
            payload: Vec::new(),
        });
    }
    reply(array_reply::<GetPortStreamOutofline>(stream))
}
