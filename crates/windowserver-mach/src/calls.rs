//! Apple's connection-level routines (event coalescing, update batching, hot keys, connection properties, cursors,
//! show and hide requests, color spaces, the display-changed seed), answered from or stored in the server's state.

use sugarplum_mig::connection::{
    AcceleratorId, AddStructuralRegionOfType, AppShowHideOp, CoalesceEventsInMask,
    CompleteServiceReq, ConnectionCall, ConnectionSetSpinning, CopyColorSpace,
    CopySessionClientDictionary, CopySpaces, CopySpacesForWindows, DequeueHideOrShowServiceReq,
    DisableUpdateForConnection, DisplayChangedSeedCheckValidity, DisplayGetRefreshTiming,
    EnsureSpaceSwitchToActiveProcess, ForceWaitCursorActive, GetConnectionProperty,
    GetOnScreenWindowCount, GetPortStreamOutofline, GetWindowListWithTags,
    GetWindowListWithTagsReply, IsCursorRegistered, IsSymbolicHotKeyEnabled, MAX_LISTED_WINDOWS,
    ObscureCursor, RECORDED_COLOR_SPACES, ReenableUpdateForConnectionSync, RegisterColorSpace,
    RemoveStructuralRegion, ReserveStructuralRegionIDRange, SetBackgroundEventMaskAndShape,
    SetConnectionProperty, SetKeyTranslationTable, SetPressureConfigurationOverride,
    SetRegisteredCursor, SetSymbolicHotKeyWithOption, ShowCursor,
    StructuralRegionSetClippedByWindow, StructuralRegionSetEventMask, StructuralRegionSetShape,
    TrackingRegionSetForceConfig, TrackingRegionSetIsEnabled, accelerator_reply, array_reply,
    bool_reply, display_data_port_reply, key_focus_reply, recorded_color_space, session_dictionary,
};
use sugarplum_mig::message::{MigError, status_reply};
use sugarplum_mig::plist::Plist;
use sugarplum_mig::routine::{ReplyMessage, RequestMessage};
use sugarplum_mig::shmem::Page;
use sugarplum_mig::window::{WordsReply, done};
use sugarplum_models::{
    ColorSpaceId, ConnectionId, Desktop, DesktopRect, EventMask, Pid, PortHandle,
    ProcessSerialNumber, ReturnCode, SpaceId, StructuralRegionId, WindowId, WindowTags,
};
use sugarplum_protocol::ServerMessage;
use sugarplum_windowserver_base::{Backings, Delivery, Effects, Window};

use crate::limits::{
    MAX_BLOB_BYTES, MAX_COLOR_SPACE_BYTES, MAX_COLOR_SPACES, MAX_CONNECTION_PROPERTIES,
    MAX_CONNECTION_PROPERTY_BYTES, MAX_HOT_KEYS_PER_CONNECTION, MAX_KEY_TABLE_BYTES,
    MAX_RESERVED_STRUCTURAL_IDS, MAX_SERVICE_REQUESTS_PER_TARGET, MAX_STREAM_REPLY_BYTES,
    MAX_STRUCTURAL_REGIONS_PER_CONNECTION,
};

use super::connection::{MachConnection, ServiceRequest};
use super::{Answer, MachWindowServer, Outcome, hot_keys, reply, words};

/// The color spaces clients registered (`RegisterColorSpace`) besides the recorded ones. The registry is the session's and
/// keeps them for good, as any client may later ask for one by its identifier.
#[derive(Default)]
pub(crate) struct ColorSpaces {
    /// Each registered property list. Its identifier is its place here, counted from 1.
    registered: Vec<Plist>,
}

impl ColorSpaces {
    /// The identifier of the color space `plist` serializes, registering it if it is new; `None` once the registry is
    /// full. A recorded color space keeps its recorded identifier. The identifiers given to others are provisional: Apple's
    /// are `CGColorSpaceGetIdentifier` values, whose derivation is not known.
    fn register(&mut self, plist: &Plist) -> Option<ColorSpaceId> {
        if let Some(&id) = RECORDED_COLOR_SPACES
            .iter()
            .find(|&&id| recorded_color_space(id).as_ref() == Some(plist))
        {
            return Some(id);
        }
        let at = if let Some(at) = self.registered.iter().position(|held| held == plist) {
            at
        } else {
            let held: usize = self.registered.iter().map(Plist::len).sum();
            if self.registered.len() >= MAX_COLOR_SPACES
                || held.saturating_add(plist.len()) > MAX_COLOR_SPACE_BYTES
            {
                return None;
            }
            self.registered.push(plist.clone());
            self.registered.len() - 1
        };
        u32::try_from(at + 1).ok().map(ColorSpaceId)
    }

    /// The property list of the color space `id`.
    fn get(&self, id: ColorSpaceId) -> Option<Plist> {
        recorded_color_space(id).or_else(|| {
            let at = usize::try_from(id.0.checked_sub(1)?).ok()?;
            self.registered.get(at).cloned()
        })
    }
}

/// The cursor names registered before any client registers one: the ones the recordings asked about and always found (16 and
/// 4 replies). `com.apple.cursor.34`, found in 1 of 4, is not among them: TextEdit registers it itself where it is not found
/// (`RegisterCursorImages`), and the one time it was found is in the recording made minutes after another TextEdit had.
const SYSTEM_CURSORS: [&str; 2] = [
    "com.apple.coregraphics.Arrow",
    "com.apple.coregraphics.IBeam",
];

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
        | C::KeyTable(_) => Outcome::Stored,
    }
}

impl<B: Backings> MachWindowServer<B> {
    pub(super) fn connection_call(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        call: ConnectionCall,
        fx: &mut Effects,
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
            C::HotKey(request) => set_hot_key(mach, &request),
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
                    bytes = request.configuration.len(),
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
                let current = request.seed == self.display_changed_seed;
                reply(bool_reply::<DisplayChangedSeedCheckValidity>(current))
            }
            C::CompleteService(request) => {
                // Dequeueing took it off the queue already: completing is the client's acknowledgement.
                let _ = request.id;
                reply(done::<CompleteServiceReq>())
            }
            C::ShowHide(request) => self.show_or_hide(client, &request),
            C::KeyFocus(_) => self.key_focus_process(),
            // Provisional: nothing is known of what it does beyond the name.
            C::EnsureSpace(_) => reply(done::<EnsureSpaceSwitchToActiveProcess>()),
            C::Dequeue(_) => dequeue_service_request(mach),
            C::CursorRegistered(request) => {
                let registered = SYSTEM_CURSORS.contains(&request.name.as_str());
                reply(bool_reply::<IsCursorRegistered>(registered))
            }
            C::SetCursor(request) => {
                mach.current_cursor = Some(request.name);
                reply(done::<SetRegisteredCursor>())
            }
            C::GetProperty(request) => connection_property(mach, client, &request),
            C::EventStream(_) => fetch_events(mach, client, pid, fx),
            C::DisplayDataPort(_) => self.display_data_port(client, pid, fx),
            // Recorded constant, 56 of 56.
            C::RefreshTiming(_) => words::<DisplayGetRefreshTiming, _>([0, 0, 0x01fc_a055, 0]),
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
            C::KeyTable(request) => self.set_key_table(client, &request.table),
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
            | C::Accelerator(_) => Err(MigError::BadArguments),
            C::SetProperty(request) => set_connection_property(mach, client, request),
        }
    }

    /// Answer a routine that needs no connection of the sender's, or `None` for one that does.
    ///
    /// The session port (`CopyColorSpace`, `RegisterColorSpace`, `IsSymbolicHotKeyEnabled`,
    /// `SetSymbolicHotKeyEnabled`, `GetSymbolicHotKeyRepresentation`, `GetSymbolicHotKeyValue`, `GetSymbolicHotKeyValuesAndStates`,
    /// `ShowCursor`, `ObscureCursor`, `AcceleratorForDisplayNumber`) is also served on sockets that have no connection yet.
    fn session_call(
        &mut self,
        client: ConnectionId,
        call: &ConnectionCall,
        fx: &mut Effects,
    ) -> Option<Answer> {
        use ConnectionCall as C;
        let ids = |ids: Vec<SpaceId>| ids.iter().flat_map(|id| id.0.to_le_bytes()).collect();
        Some(match call {
            C::ColorSpace(request) => self.color_space(request.id),
            C::RegisterColorSpace(request) => {
                reply(self.register_color_space(client, &request.plist))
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
            C::Accelerator(request) => reply(accelerator_reply(AcceleratorId(request.unit))),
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
                self.next_service_request = self.next_service_request.wrapping_add(1);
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

    /// `GetKeyFocusProcess`: the front app, if it registered an application.
    fn key_focus_process(&self) -> Answer {
        let active = self.server.active_pid();
        let psn = active.and_then(|pid| self.clients.psn_of(pid));
        reply(key_focus_reply(
            psn.unwrap_or(ProcessSerialNumber { high: 0, low: 0 }),
            psn.is_some(),
        ))
    }

    /// `GetRealtimeDisplayDataShmemPort`: the process's page of realtime display data.
    fn display_data_port(&mut self, client: ConnectionId, pid: Pid, fx: &mut Effects) -> Answer {
        let page = self.page(client, pid, Page::RealtimeDisplayData, &[], fx);
        page.map_or(Err(MigError::BadArguments), |page| {
            reply(display_data_port_reply(page))
        })
    }

    /// `ReserveStructuralRegionIDRange`: a range of ids for this connection alone. Ranges never overlap, so an id names one
    /// connection's region.
    fn reserve_structural_ids(
        &mut self,
        client: ConnectionId,
        request: &ReserveStructuralRegionIDRange,
    ) -> Answer {
        let Some(mach) = self.clients.mach_mut(client) else {
            return Err(MigError::BadArguments);
        };
        let count = u64::from(request.count.max(1));
        let reserved: u64 = mach
            .structural_ranges
            .iter()
            .map(|range| range.end.0 - range.start.0)
            .sum();
        let first = self.next_structural_id;
        let Some(end) = first.0.checked_add(count).map(StructuralRegionId) else {
            return refuse::<ReserveStructuralRegionIDRange>();
        };
        if reserved.saturating_add(count) > MAX_RESERVED_STRUCTURAL_IDS {
            return refuse::<ReserveStructuralRegionIDRange>();
        }
        mach.structural_ranges.push(first..end);
        self.next_structural_id = end;
        words::<ReserveStructuralRegionIDRange, _>([first.0 as u32, (first.0 >> 32) as u32])
    }

    /// `AddStructuralRegionOfType`. The id lies in a range this connection reserved, the window is the sender's (or 0,
    /// which is no window) and the connection holds a bounded number of regions. A refused request has no reply port:
    /// nothing is stored.
    fn add_structural_region(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: AddStructuralRegionOfType,
    ) -> Answer {
        let Some(mach) = self.clients.mach(client) else {
            return Err(MigError::BadArguments);
        };
        let in_range = mach
            .structural_ranges
            .iter()
            .any(|range| range.contains(&request.id));
        let holds = self
            .structural
            .values()
            .filter(|region| region.owner == client)
            .count();
        let replaces = self.structural.contains_key(&request.id);
        let own_window =
            request.wid == WindowId::NONE || self.server.owns_window(client, pid, request.wid);
        if !in_range
            || !own_window
            || (!replaces && holds >= MAX_STRUCTURAL_REGIONS_PER_CONNECTION)
            || request.shape.encode().len() > MAX_BLOB_BYTES
        {
            peer_warn!(
                self,
                client,
                "structural region refused",
                cid = client.0,
                id = request.id.0,
                wid = request.wid.0,
                in_range,
                own_window,
                "AddStructuralRegionOfType refused"
            );
            return reply(done::<AddStructuralRegionOfType>());
        }
        self.structural.insert(
            request.id,
            super::StructuralRegion {
                owner: client,
                wid: request.wid,
                kind: request.kind,
                shape: request.shape,
                event_mask: EventMask::empty(),
                clipped_by: WindowId::NONE,
                enabled: false,
            },
        );
        reply(done::<AddStructuralRegionOfType>())
    }

    /// `RemoveStructuralRegion`: drop a region the client added.
    fn remove_structural_region(&mut self, client: ConnectionId, id: StructuralRegionId) -> Answer {
        if self
            .structural
            .get(&id)
            .is_some_and(|region| region.owner == client)
        {
            self.structural.remove(&id);
        }
        reply(done::<RemoveStructuralRegion>())
    }

    /// `TrackingRegionSetForceConfig`. Checked as Big Sur checks it, which lets every connection of a region's process change
    /// the region, and then dropped: there is no trackpad that senses pressure.
    fn set_force_config(&self, pid: Pid, request: &TrackingRegionSetForceConfig) -> Vec<u8> {
        let code = match self.structural.get(&request.id) {
            None => ReturnCode::CG_ILLEGAL_ARGUMENT,
            Some(region) if self.server.pid_of(region.owner) != Some(pid) => {
                ReturnCode::CG_INVALID_OPERATION
            }
            Some(_) if !request.has_valid_configuration() => ReturnCode::CG_FAILURE,
            Some(_) => ReturnCode::SUCCESS,
        };
        tracing::debug!(
            id = request.id.0,
            bytes = request.configuration.len(),
            status = code.0,
            "TrackingRegionSetForceConfig: not acted on"
        );
        status_reply(TrackingRegionSetForceConfig::ID, code)
    }

    /// `SetKeyTranslationTable`: the keyboard layout every Mach client's key events are translated with.
    fn set_key_table(&mut self, client: ConnectionId, table: &[u8]) -> Answer {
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
        reply(done::<SetKeyTranslationTable>())
    }

    /// `SetBackgroundEventMaskAndShape`. The overlay's SLSSetBackgroundEventMask and this are one request to the server: the
    /// mask, and a shape (an empty one keeps no area, as the socket path has it).
    fn set_background_shape(
        &mut self,
        client: ConnectionId,
        request: SetBackgroundEventMaskAndShape,
        fx: &mut Effects,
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
        self.server
            .set_background(client, client.0, request.mask, Some(rects), fx);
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

    /// Change a structural region the client added.
    fn structural_change(
        &mut self,
        client: ConnectionId,
        id: StructuralRegionId,
        change: impl FnOnce(&mut super::StructuralRegion),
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

    /// Register a color space and answer its identifier. An empty or unreadable property list, and one past the
    /// registry's limits, get status 1000.
    fn register_color_space(&mut self, client: ConnectionId, plist: &Plist) -> Vec<u8> {
        let refused = status_reply(RegisterColorSpace::ID, ReturnCode::CG_FAILURE);
        // The size is checked before the bytes are read.
        if plist.len() > MAX_COLOR_SPACE_BYTES || plist.read().is_none() {
            peer_warn!(
                self,
                client,
                "color space refused",
                cid = client.0,
                len = plist.len(),
                "color space refused: not a property list this server reads"
            );
            return refused;
        }
        match self.color_spaces.register(plist) {
            Some(id) => ReplyMessage::encode(&WordsReply::<RegisterColorSpace, 1>::new([id.0])),
            None => {
                peer_warn!(
                    self,
                    client,
                    "color space limit",
                    cid = client.0,
                    len = plist.len(),
                    "color space refused: over a limit"
                );
                refused
            }
        }
    }

    /// The serialized color space for an identifier: a recorded or a registered one.
    fn color_space(&self, id: ColorSpaceId) -> Answer {
        match self.color_spaces.get(id) {
            Some(plist) => reply(array_reply::<CopyColorSpace>(plist)),
            None => Err(MigError::BadArguments),
        }
    }
}

/// The answer to a request that is refused for a limit or an argument: the status reply `kCGErrorFailure`, nothing changed.
fn refuse<R: RequestMessage>() -> Answer {
    reply(status_reply(R::ID, ReturnCode::CG_FAILURE))
}

/// `SetSymbolicHotKeyWithOption`: one entry for each hot key id, so a repeat replaces it.
fn set_hot_key(mach: &mut MachConnection, request: &SetSymbolicHotKeyWithOption) -> Answer {
    if !mach.hot_keys.contains_key(&request.hot_key)
        && mach.hot_keys.len() >= MAX_HOT_KEYS_PER_CONNECTION
    {
        return refuse::<SetSymbolicHotKeyWithOption>();
    }
    mach.hot_keys.insert(
        request.hot_key,
        [
            request.kind,
            request.zero,
            request.hot_key.0,
            request.option,
        ],
    );
    reply(done::<SetSymbolicHotKeyWithOption>())
}

/// `DequeueHideOrShowServiceReq`: take the oldest show or hide request. Empty queue: the recordings only show a request
/// being there, so the answer for none is zeros.
fn dequeue_service_request(mach: &mut MachConnection) -> Answer {
    let next = mach.service_requests.pop_front();
    words::<DequeueHideOrShowServiceReq, _>(next.map_or([0; 4], |next| {
        [next.op, next.id, next.psn.high, next.psn.low]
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
    fx: &mut Effects,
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
    fx: &mut Effects,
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
