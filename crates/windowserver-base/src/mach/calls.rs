//! Apple's connection-level routines (event coalescing, update batching, hot keys, connection properties, cursors,
//! show and hide requests, color spaces, the display-changed seed), answered from or stored in the server's state.

use sugarplum_mig::connection::{
    ConnectionCall, DequeueHideOrShowServiceReq, GetOnScreenWindowCount,
    GetSymbolicHotKeyRepresentation, GetSymbolicHotKeyRepresentationReply,
    GetWindowListWithTagsReply, HotKeyKind, HotKeyRepresentation, IsSymbolicHotKeyEnabled,
    LAST_SYMBOLIC_HOT_KEY, MAX_LISTED_WINDOWS, RECORDED_COLOR_SPACES, RegisterColorSpace,
    array_reply, bool_reply, display_data_port_reply, key_focus_reply, recorded_color_space,
};
use sugarplum_mig::message::{MigError, status_reply};
use sugarplum_mig::routine::{ReplyMessage, RequestMessage};
use sugarplum_mig::window::{WordsReply, done};
use sugarplum_models::{
    ColorSpaceId, ConnectionId, EventMask, Pid, ProcessSerialNumber, ReturnCode,
    StructuralRegionId, SymbolicHotKey, WindowTags,
};

use crate::limits::{
    MAX_BLOB_BYTES, MAX_COLOR_SPACE_BYTES, MAX_COLOR_SPACES, MAX_CONNECTION_PROPERTIES,
    MAX_CONNECTION_PROPERTY_BYTES, MAX_HOT_KEYS_PER_CONNECTION, MAX_KEY_TABLE_BYTES,
    MAX_RESERVED_STRUCTURAL_IDS, MAX_SERVICE_REQUESTS_PER_TARGET, MAX_STREAM_REPLY_BYTES,
    MAX_STRUCTURAL_REGIONS_PER_CONNECTION,
};

use super::connection::ServiceRequest;
use super::{Answer, Outcome};
use crate::{Backings, Effects, Window, WindowServer};

/// The color spaces clients registered (`RegisterColorSpace`) besides the recorded ones. The registry is the session's and
/// keeps them for good, as any client may later ask for one by its identifier.
#[derive(Default)]
pub(crate) struct ColorSpaces {
    /// Each registered property list. Its identifier is its place here, counted from 1.
    registered: Vec<Vec<u8>>,
}

impl ColorSpaces {
    /// The identifier of the color space `plist` serializes, registering it if it is new; `None` once the registry is
    /// full. A recorded color space keeps its recorded identifier. The identifiers given to others are provisional: Apple's
    /// are `CGColorSpaceGetIdentifier` values, whose derivation is not known.
    fn register(&mut self, plist: &[u8]) -> Option<ColorSpaceId> {
        if let Some(&id) = RECORDED_COLOR_SPACES
            .iter()
            .find(|&&id| recorded_color_space(id) == Some(plist))
        {
            return Some(id);
        }
        let at = if let Some(at) = self.registered.iter().position(|held| held == plist) {
            at
        } else {
            let held: usize = self.registered.iter().map(Vec::len).sum();
            if self.registered.len() >= MAX_COLOR_SPACES
                || held.saturating_add(plist.len()) > MAX_COLOR_SPACE_BYTES
            {
                return None;
            }
            self.registered.push(plist.to_vec());
            self.registered.len() - 1
        };
        u32::try_from(at + 1).ok().map(ColorSpaceId)
    }

    /// The property list of the color space `id`.
    fn get(&self, id: ColorSpaceId) -> Option<&[u8]> {
        recorded_color_space(id).or_else(|| {
            let at = usize::try_from(id.0.checked_sub(1)?).ok()?;
            self.registered.get(at).map(Vec::as_slice)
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
        | C::RegisterColorSpace(_)
        | C::SeedValid(_)
        | C::KeyFocus(_)
        | C::CursorRegistered(_)
        | C::ColorSpace(_)
        | C::GetProperty(_) => Outcome::Answered,
        C::Coalesce(_)
        | C::DisableUpdate(_)
        | C::ReenableUpdate(_)
        | C::HotKey(_)
        | C::SetCursor(_)
        | C::SetProperty(_)
        | C::ShowHide(_)
        | C::CompleteService(_)
        | C::Dequeue(_) => Outcome::Stored,
        C::Spaces(_) | C::SpacesForWindows(_) | C::SessionDictionary(_) => Outcome::Answered,
        C::EventStream(_) => Outcome::Answered,
        C::EnsureSpace(_) | C::DisplayDataPort(_) | C::RefreshTiming(_) => Outcome::Provisional,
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

impl<B: Backings> WindowServer<B> {
    pub(super) fn connection_call(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        call: ConnectionCall,
        fx: &mut Effects,
    ) -> Answer {
        use ConnectionCall as C;
        let reply = |bytes: Vec<u8>| Ok(Some(bytes));
        // A request that is refused for a limit or an argument: the status reply `kCGErrorFailure`, nothing changed.
        let refuse = |id| Ok(Some(status_reply(id, ReturnCode::CG_FAILURE)));
        // The session port (`CopyColorSpace`, `RegisterColorSpace`, `IsSymbolicHotKeyEnabled`,
        // `GetSymbolicHotKeyRepresentation`) is also served on sockets that have no connection yet.
        match &call {
            C::ColorSpace(request) => return self.color_space(request.id),
            C::RegisterColorSpace(request) => {
                return Ok(Some(self.register_color_space(client, &request.plist)));
            }
            // Nothing in this server disables a symbolic hot key, so every one it knows of is enabled.
            C::HotKeyEnabled(request) => {
                let enabled = request.hot_key <= LAST_SYMBOLIC_HOT_KEY;
                return reply(ReplyMessage::encode(&WordsReply::<
                    IsSymbolicHotKeyEnabled,
                    1,
                >::new([u32::from(
                    enabled,
                )])));
            }
            // Any client may ask about any connection; 0 is all of them.
            C::OnScreenCount(request) => {
                let count = self.windows_by_order(request.cid, true).count();
                return reply(ReplyMessage::encode(
                    &WordsReply::<GetOnScreenWindowCount, 1>::new([count as u32]),
                ));
            }
            C::WindowList(request) => {
                let (any_set, any_clear) = (request.any_set, request.any_clear);
                let windows = self
                    .windows_by_order(request.cid, request.on_screen)
                    // An empty mask takes every window.
                    .filter(|win| {
                        (any_set == WindowTags::default() || win.tags.intersects(any_set))
                            && (any_clear == WindowTags::default() || !win.tags.contains(any_clear))
                    })
                    .take(request.max.min(MAX_LISTED_WINDOWS) as usize)
                    .map(Window::wid)
                    .collect();
                return reply(ReplyMessage::encode(&GetWindowListWithTagsReply {
                    windows,
                }));
            }
            C::HotKeyRepresentation(request) => {
                return Ok(Some(self.hot_key_representation(client, request.hot_key)));
            }
            // The Spaces model's own functions, which the socket path's Spaces requests (`List`, `ForWindows`) reach.
            C::Spaces(request) => {
                let ids = self.spaces.list(request.mask);
                return Ok(Some(array_reply::<sugarplum_mig::connection::CopySpaces>(
                    ids.iter().flat_map(|id| id.0.to_le_bytes()).collect(),
                )));
            }
            C::SpacesForWindows(request) => {
                let ids = self
                    .spaces
                    .spaces_for_windows(request.mask, &request.windows);
                return Ok(Some(array_reply::<
                    sugarplum_mig::connection::CopySpacesForWindows,
                >(
                    ids.iter().flat_map(|id| id.0.to_le_bytes()).collect(),
                )));
            }
            // The server's own session: its user, and the request's audit session and uid, echoed.
            C::SessionDictionary(request) => {
                return Ok(Some(array_reply::<
                    sugarplum_mig::connection::CopySessionClientDictionary,
                >(
                    sugarplum_mig::connection::session_dictionary(
                        request,
                        &self.config.session_user,
                    ),
                )));
            }
            _ => {}
        }
        let Some(mach) = self.sessions.mach_mut(client) else {
            return Err(MigError::BadArguments);
        };
        match call {
            C::Coalesce(request) => {
                mach.coalesce_mask = request.mask;
                reply(done::<sugarplum_mig::connection::CoalesceEventsInMask>())
            }
            C::DisableUpdate(_) => {
                mach.updates_disabled = mach.updates_disabled.saturating_add(1);
                reply(done::<sugarplum_mig::connection::DisableUpdateForConnection>())
            }
            C::ReenableUpdate(_) => {
                mach.updates_disabled = mach.updates_disabled.saturating_sub(1);
                reply(done::<
                    sugarplum_mig::connection::ReenableUpdateForConnectionSync,
                >())
            }
            C::HotKey(request) => {
                // One entry for each hot key id: a repeat replaces it.
                if !mach.hot_keys.contains_key(&request.hot_key)
                    && mach.hot_keys.len() >= MAX_HOT_KEYS_PER_CONNECTION
                {
                    return refuse(sugarplum_mig::connection::SetSymbolicHotKeyWithOption::ID);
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
                reply(done::<sugarplum_mig::connection::SetSymbolicHotKeyWithOption>())
            }
            C::SeedValid(request) => {
                let current = request.seed == self.display_changed_seed;
                reply(bool_reply::<
                    sugarplum_mig::connection::DisplayChangedSeedCheckValidity,
                >(current))
            }
            C::CompleteService(request) => {
                // Dequeueing took it off the queue already: completing is the client's acknowledgement.
                let _ = request.id;
                reply(done::<sugarplum_mig::connection::CompleteServiceReq>())
            }
            C::ShowHide(request) => {
                // Queue it for the process it names; the target finds it with DequeueHideOrShowServiceReq. Nothing wakes
                // the target yet: that needs the event path.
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
                let target = self.sessions.application(psn).map(|(target, _)| target);
                let queued = target
                    .and_then(|target| self.sessions.mach_mut(target))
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
                reply(done::<sugarplum_mig::connection::AppShowHideOp>())
            }
            C::KeyFocus(_) => {
                let active = self.sessions.active;
                let psn = active.and_then(|pid| self.sessions.psn_of(pid));
                reply(key_focus_reply(
                    psn.unwrap_or(ProcessSerialNumber { high: 0, low: 0 }),
                    psn.is_some(),
                ))
            }
            // Provisional: nothing is known of what it does beyond the name.
            C::EnsureSpace(_) => reply(done::<
                sugarplum_mig::connection::EnsureSpaceSwitchToActiveProcess,
            >()),
            C::Dequeue(_) => {
                // Empty queue: the recordings only show a request being there, so the answer for none is zeros.
                let next = mach.service_requests.pop_front();
                let words = next.map_or([0; 4], |next| {
                    [next.op, next.id, next.psn.high, next.psn.low]
                });
                reply(ReplyMessage::encode(&WordsReply::<
                    DequeueHideOrShowServiceReq,
                    4,
                >::new(words)))
            }
            C::CursorRegistered(request) => {
                let registered = SYSTEM_CURSORS.contains(&request.name.as_str());
                reply(bool_reply::<sugarplum_mig::connection::IsCursorRegistered>(
                    registered,
                ))
            }
            C::SetCursor(request) => {
                mach.current_cursor = Some(request.name);
                reply(done::<sugarplum_mig::connection::SetRegisteredCursor>())
            }
            C::GetProperty(request) => {
                // The connection named is the sender's own.
                if request.cid != client {
                    return refuse(sugarplum_mig::connection::GetConnectionProperty::ID);
                }
                let value = mach
                    .properties
                    .get(&request.name)
                    .cloned()
                    .unwrap_or_default();
                reply(array_reply::<
                    sugarplum_mig::connection::GetConnectionProperty,
                >(value))
            }
            // The client was woken for what is queued: hand it up to a reply's worth. It is woken again at once for
            // what stays, and not otherwise, so a client that fetches with nothing queued clears its wakeup.
            C::EventStream(_) => {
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
                    fx.deliveries.push(crate::Delivery {
                        to: client,
                        pid,
                        message: sugarplum_protocol::ServerMessage::MachWake {
                            port: mach.event_port,
                        },
                        payload: Vec::new(),
                    });
                }
                reply(array_reply::<
                    sugarplum_mig::connection::GetPortStreamOutofline,
                >(stream))
            }
            C::DisplayDataPort(_) => {
                let page = self.page(
                    client,
                    pid,
                    sugarplum_mig::shmem::Page::RealtimeDisplayData,
                    &[],
                    fx,
                );
                page.map_or(Err(MigError::BadArguments), |page| {
                    reply(display_data_port_reply(page))
                })
            }
            // Recorded constant, 56 of 56.
            C::RefreshTiming(_) => reply(ReplyMessage::encode(&WordsReply::<
                sugarplum_mig::connection::DisplayGetRefreshTiming,
                4,
            >::new([
                0,
                0,
                0x01fc_a055,
                0,
            ]))),
            C::ReserveRegions(request) => {
                // A range of ids for this connection alone: ranges never overlap, so an id names one connection's region.
                let count = u64::from(request.count.max(1));
                let reserved: u64 = mach
                    .structural_ranges
                    .iter()
                    .map(|range| range.end.0 - range.start.0)
                    .sum();
                let first = self.next_structural_id;
                let Some(end) = first.0.checked_add(count).map(StructuralRegionId) else {
                    return refuse(sugarplum_mig::connection::ReserveStructuralRegionIDRange::ID);
                };
                if reserved.saturating_add(count) > MAX_RESERVED_STRUCTURAL_IDS {
                    return refuse(sugarplum_mig::connection::ReserveStructuralRegionIDRange::ID);
                }
                mach.structural_ranges.push(first..end);
                self.next_structural_id = end;
                reply(ReplyMessage::encode(&WordsReply::<
                    sugarplum_mig::connection::ReserveStructuralRegionIDRange,
                    2,
                >::new([
                    first.0 as u32,
                    (first.0 >> 32) as u32,
                ])))
            }
            C::AddRegion(request) => {
                // The id lies in a range this connection reserved, the window is the sender's (or 0, which is no window) and
                // the connection holds a bounded number of regions. A refused request has no reply port: nothing is stored.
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
                let own_window = request.wid == sugarplum_models::WindowId::NONE
                    || self.owns_window(client, pid, request.wid);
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
                    return reply(done::<sugarplum_mig::connection::AddStructuralRegionOfType>());
                }
                self.structural.insert(
                    request.id,
                    super::StructuralRegion {
                        owner: client,
                        wid: request.wid,
                        kind: request.kind,
                        shape: request.shape,
                        event_mask: EventMask::empty(),
                        clipped_by: sugarplum_models::WindowId::NONE,
                        enabled: false,
                    },
                );
                reply(done::<sugarplum_mig::connection::AddStructuralRegionOfType>())
            }
            C::RegionEventMask(request) => {
                self.structural_change(client, request.id, |region| {
                    region.event_mask = request.mask
                });
                reply(done::<
                    sugarplum_mig::connection::StructuralRegionSetEventMask,
                >())
            }
            C::RegionClipped(request) => {
                self.structural_change(client, request.id, |region| {
                    region.clipped_by = request.window
                });
                reply(done::<
                    sugarplum_mig::connection::StructuralRegionSetClippedByWindow,
                >())
            }
            C::RegionShape(request) => {
                self.structural_change(client, request.id, |region| {
                    region.shape = request.shape;
                });
                reply(done::<sugarplum_mig::connection::StructuralRegionSetShape>())
            }
            C::RemoveRegion(request) => {
                let id = request.id;
                if self
                    .structural
                    .get(&id)
                    .is_some_and(|region| region.owner == client)
                {
                    self.structural.remove(&id);
                }
                reply(done::<sugarplum_mig::connection::RemoveStructuralRegion>())
            }
            C::TrackingEnabled(request) => {
                self.structural_change(client, request.id, |region| {
                    region.enabled = request.enabled
                });
                reply(done::<sugarplum_mig::connection::TrackingRegionSetIsEnabled>())
            }
            C::KeyTable(request) => {
                if request.table.len() > MAX_KEY_TABLE_BYTES {
                    return refuse(sugarplum_mig::connection::SetKeyTranslationTable::ID);
                }
                if let Err(error) = self.key_translation.set_table(&request.table) {
                    peer_warn!(
                        self,
                        client,
                        "key translation table unusable",
                        cid = client.0,
                        bytes = request.table.len(),
                        %error,
                        "SetKeyTranslationTable: the table cannot be read, so the session has none"
                    );
                }
                reply(done::<sugarplum_mig::connection::SetKeyTranslationTable>())
            }
            // The overlay's SLSSetBackgroundEventMask and this are one request to the server: the mask, and a shape
            // (an empty one keeps no area, as the socket path has it).
            C::BackgroundMask(request) => {
                // The recorded shapes fit the 1280x800 display, which does not establish their unit; the socket path's
                // `BackgroundEvents` carries desktop rectangles, and the overlay sends them, so it is read as desktop points.
                let rects: Vec<_> = request
                    .shape
                    .cast_unit::<sugarplum_models::Desktop>()
                    .boxes()
                    .into_iter()
                    .map(sugarplum_models::DesktopRect::from_box)
                    .collect();
                self.set_background(client, client.0, request.mask, Some(rects), fx);
                reply(done::<
                    sugarplum_mig::connection::SetBackgroundEventMaskAndShape,
                >())
            }
            // Answered above, before the connection is looked up.
            C::Spaces(_)
            | C::SpacesForWindows(_)
            | C::SessionDictionary(_)
            | C::ColorSpace(_)
            | C::RegisterColorSpace(_)
            | C::HotKeyEnabled(_)
            | C::HotKeyRepresentation(_)
            | C::WindowList(_)
            | C::OnScreenCount(_) => Err(MigError::BadArguments),
            C::SetProperty(request) => {
                if request.cid != client
                    || request.plist.len() > MAX_CONNECTION_PROPERTY_BYTES
                    || (!mach.properties.contains_key(&request.key)
                        && mach.properties.len() >= MAX_CONNECTION_PROPERTIES)
                {
                    return refuse(sugarplum_mig::connection::SetConnectionProperty::ID);
                }
                mach.properties.insert(request.key, request.plist);
                reply(done::<sugarplum_mig::connection::SetConnectionProperty>())
            }
        }
    }

    /// The windows of the connection `cid`, or all of them for 0, that are ordered in or that are not, front to back.
    fn windows_by_order(
        &self,
        cid: ConnectionId,
        ordered_in: bool,
    ) -> impl Iterator<Item = &Window> {
        self.stacking
            .front_to_back(&self.windows)
            .into_iter()
            .filter(move |win| cid == ConnectionId(0) || win.owner == cid)
            .filter(move |win| win.is_ordered_in() == ordered_in)
    }

    /// How a symbolic hot key is pressed: its default, as nothing in this server changes one.
    fn hot_key_representation(&mut self, client: ConnectionId, hot_key: SymbolicHotKey) -> Vec<u8> {
        /// What a symbolic hot key is pressed with before anyone changes it: an entry of the defaults table in Apple's
        /// server. Only `0xa4` is here, the one id a recorded client asks about.
        const fn default_hot_key(hot_key: SymbolicHotKey) -> Option<HotKeyRepresentation> {
            match hot_key.0 {
                0xa4 => Some(HotKeyRepresentation {
                    kind: HotKeyKind::Modifiers,
                    parameters: [0x1e_0000, 0x80_0000, 0],
                    flags: 8,
                }),
                _ => None,
            }
        }

        if hot_key > LAST_SYMBOLIC_HOT_KEY {
            return status_reply(
                GetSymbolicHotKeyRepresentation::ID,
                ReturnCode::CG_RANGE_CHECK,
            );
        }
        if let Some(representation) = default_hot_key(hot_key) {
            return ReplyMessage::encode(&GetSymbolicHotKeyRepresentationReply {
                hot_key,
                representation,
            });
        }
        peer_warn!(
            self,
            client,
            "symbolic hot key without a default",
            cid = client.0,
            hot_key = hot_key.0,
            "GetSymbolicHotKeyRepresentation refused: this server has no default for the hot key"
        );
        status_reply(GetSymbolicHotKeyRepresentation::ID, ReturnCode::CG_FAILURE)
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
    fn register_color_space(&mut self, client: ConnectionId, plist: &[u8]) -> Vec<u8> {
        let refused = status_reply(RegisterColorSpace::ID, ReturnCode::CG_FAILURE);
        // The size is checked before the bytes are read.
        if plist.len() > MAX_COLOR_SPACE_BYTES || sugarplum_mig::plist::read(plist).is_none() {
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
            Some(plist) => Ok(Some(
                array_reply::<sugarplum_mig::connection::CopyColorSpace>(plist.to_vec()),
            )),
            None => Err(MigError::BadArguments),
        }
    }
}
