//! Apple's window routines, answered by the same functions the socket protocol's window messages use.
//!
//! Each handler builds the [`ClientMessage`] the Rust SkyLight overlay would have sent for the same SkyLight call and
//! applies it with [`WindowServer::apply`](sugarplum_windowserver_base::WindowServer::apply), or reads the window's state; so a window made
//! over Mach is the same window as one made over the socket, and the existing tests of `apply` cover both. What the
//! socket protocol has no state for is stored beside the window ([`MachWindow`]) so a getter returns what was set.

mod ordering;
mod state;

use std::time::Duration;

use euclid::Transform2D;
use sugarplum_mig::connection::bool_reply;
use sugarplum_mig::message::MigError;
use sugarplum_mig::message::status_reply;
use sugarplum_mig::routine::{ReplyMessage, RequestMessage};
use sugarplum_mig::window::{
    BlockWindowOrdering, CopyManagedDisplayForWindow, CreateWindow, CreateWindowReply,
    DeleteWindowProperty, DeleteWindowRegion, DoDeferredOrdering, GetWindowColorProfile,
    GetWindowDepth, GetWindowHasAlpha, GetWindowLevel, GetWindowOwner, GetWindowRightHolder,
    GetWindowSnappingRects2, GetWindowSnappingRects2Reply, GetWindowTags, GetWindowTransform,
    MoveWindowOnMatchingDisplayChangedSeed, MovementGroupReply, OrderFrontConditionally,
    OrderingGroupReply, PackagesEnableWindowOcclusionNotifications, PackagesSetWindowConstraints,
    PropertyValue, RemoveWindowFromWindowOrderingGroup, ReorderWindows, ResolutionReply,
    SetMouseFocusWindow, SetWindowColorProfile, SetWindowCornerMask, SetWindowEventMask,
    SetWindowEventShape, SetWindowHasAlpha, SetWindowHasKeyAppearance, SetWindowHasMainAppearance,
    SetWindowIsOneShot, SetWindowLevel, SetWindowListAlpha, SetWindowListTags,
    SetWindowOpaqueShape, SetWindowProperty, SetWindowRegionInline, SetWindowResolution,
    SetWindowShadowParametersWithStretch, SetWindowTransform, ShapeBoundsReply, ShapeWindow,
    SnappingEdges, SnappingRect, TerminateWindow, WINDOW_STATE_PAGE_SIZE, WindowCall,
    WindowIsOrderedIn, WindowRight, WindowSetActiveShadowLegacy, WindowSetShadowProperties,
    WindowSetTrustedForObscuring, WindowTransformReply, done,
};
use sugarplum_models::{
    ConnectionId, Desktop, DesktopPoint, DesktopRect, MemoryAccess, OrderPlace, Pid, PixelScale,
    ReturnCode, Seq, TransformPlacement, WindowId, WindowLevel, WindowTags,
};
use sugarplum_protocol::{ClientMessage, FadeProperty};
use sugarplum_windowserver_base::{Backings, Effects, Window, WindowKey, WindowTransform};

use crate::MachWindowServer;
use crate::request::{Answer, Outcome, reply, words};

pub use state::MachWindow;
pub(crate) use state::WindowState;

use state::DEFAULT_COLOR_SPACE;

pub(super) const fn outcome(call: &WindowCall) -> Outcome {
    use WindowCall as W;
    match call {
        W::Create(_)
        | W::Shape(_)
        | W::SetLevel(_)
        | W::GetLevel(_)
        | W::Terminate(_)
        | W::Order(_)
        | W::Commit(_)
        | W::Find(_)
        | W::RoutingRecords(_)
        | W::SetTags(_)
        | W::GetTags(_)
        | W::SetResolution(_)
        | W::GetResolution(_)
        | W::SetHasAlpha(_)
        | W::GetHasAlpha(_)
        | W::IsOrderedIn(_)
        | W::DeferredOrdering(_)
        | W::MenuBars(_)
        | W::ShapeBounds(_)
        | W::GetTransform(_)
        | W::SetTransform(_)
        | W::SetAlpha(_)
        | W::SnappingRects(_) => Outcome::Answered,
        W::OpaqueShape(_)
        | W::EventShape(_)
        | W::SetEventMask(_)
        | W::SetOneShot(_)
        | W::SetColorProfile(_)
        | W::GetColorProfile(_)
        | W::EnableOcclusion(_)
        | W::SetProperty(_)
        | W::DeleteProperty(_) => Outcome::Stored,
        W::Constraints(_) => Outcome::Stored,
        W::GetDepth(_)
        | W::MovementGroup(_)
        | W::ManagedDisplay(_)
        | W::Reorder(_)
        | W::BlockOrdering(_)
        | W::MouseFocus(_) => Outcome::Provisional,
        W::OrderingGroup(_)
        | W::AddToOrderingGroup(_)
        | W::RemoveFromOrderingGroup(_)
        | W::Owner(_)
        | W::RightHolder(_)
        | W::OrderFront(_)
        | W::MoveOnSeed(_)
        | W::SetRegion(_)
        | W::DeleteRegion(_) => Outcome::Answered,
        W::ShadowParameters(_)
        | W::ActiveShadow(_)
        | W::KeyAppearance(_)
        | W::MainAppearance(_)
        | W::ShadowProperties(_)
        | W::CornerMask(_)
        | W::TrustedForObscuring(_) => Outcome::Stored,
    }
}

/// The `CreateWindow` flags word of the windows that Big Sur answers have an alpha channel (see the `W::Create` handler).
const CREATE_FLAGS_WITH_ALPHA: u32 = 0x94;

impl<B: Backings> MachWindowServer<B> {
    /// Check a window request and carry it out.
    pub(super) fn window_call(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        call: WindowCall,
        fx: &mut Effects,
    ) -> Answer {
        use WindowCall as W;
        let id = request_id(&call);
        if let W::DeferredOrdering(request) = &call {
            // Apple's server brings the window to the front if `force` is set or the event number is newer than the last one
            // it handled, then activates the process if `activate` is set (docs/internals/windowserver-mig.md, "Smaller
            // routines"). Ours completes the pending click only, as the socket path does, and does not act on the two flags.
            tracing::debug!(
                pid = pid.0,
                wid = request.wid.0,
                psn = %request.psn,
                force = request.force,
                activate = request.activate,
                event_time_ns = request.event_time.as_nanos(),
                event_number = request.event_number,
                activation_number = request.activation_number,
                "deferred ordering over Mach"
            );
        }
        // The status of a request that names no window of this server: nothing changes.
        let failure = status_reply(id, ReturnCode::CG_FAILURE);
        // The requests that name no window, or that have an answer of their own for one the sender may not change.
        match &call {
            W::SetTags(request) => {
                return self.set_window_list_tags(client, pid, request, failure, fx);
            }
            W::Terminate(request) => return self.terminate_window(client, pid, request.wid, fx),
            W::Order(request) => return self.order_window(client, pid, *request, fx),
            W::Commit(request) => return self.commit_transaction(client, pid, request, fx),
            W::Find(request) => return self.find_window_at(*request),
            W::RoutingRecords(request) => return self.routing_records_at(*request),
            W::SnappingRects(request) => return self.snapping_rects(request),
            // Apple's server compares the number with a counter of the orderings it did. There is none here, so nothing is
            // ever held back.
            W::BlockOrdering(request) => {
                if request.number != 0 {
                    tracing::debug!(
                        pid = pid.0,
                        number = request.number,
                        "BlockWindowOrdering: not acted on"
                    );
                }
                return words::<BlockWindowOrdering, _>([0]);
            }
            W::MouseFocus(request) => {
                tracing::debug!(
                    pid = pid.0,
                    wid = request.wid.0,
                    "SetMouseFocusWindow: not acted on"
                );
                return reply(done::<SetMouseFocusWindow>());
            }
            _ => {}
        }
        let window = named_window(&call);
        let names_a_window = !matches!(call, W::Create(_) | W::Reorder(_) | W::MenuBars(_));
        let getter = is_getter(&call);
        // A window that does not exist, window 0 included, is answered with 1000 and nothing changes.
        let existing = self.server.find_window(window).map(|win| win.key());
        if names_a_window && existing.is_none() {
            // The menu bar is no window of the state's, but clients ask about it: a press on the bar and `FindWindow` name it.
            // Only the requests seen for it are answered. Unlike `FindWindow`, `GetWindowOwner` names the connection it really
            // belongs to, WindowServer's own 0, and not the front app's.
            if window == WindowId::MENU_BAR {
                match &call {
                    W::Owner(_) => {
                        return words::<GetWindowOwner, _>(owner_words(ConnectionId::default()));
                    }
                    // As in `FindWindow`: the front app's, or none.
                    W::RightHolder(request) => {
                        let owner = self.server.menu_bar_owner().unwrap_or_default();
                        return right_holder(request.right, Some(owner));
                    }
                    W::GetLevel(_) => {
                        let level = i32::from(WindowLevel::MainMenu);
                        return words::<GetWindowLevel, _>([level.cast_unsigned()]);
                    }
                    // The bar starts at the desktop's origin.
                    W::GetTransform(request) => {
                        return window_transform(*request, None);
                    }
                    _ => {}
                }
            }
            tracing::debug!(
                pid = pid.0,
                wid = window.0,
                id = id.0,
                "Mach window request for no window"
            );
            return reply(failure);
        }
        // A getter on another process's window reads it by its number, whoever owns it.
        let key = if getter {
            existing.unwrap_or((pid, window))
        } else {
            (pid, window)
        };
        if names_a_window && !getter && !self.server.may_change_window(client, pid, window) {
            tracing::debug!(
                pid = pid.0,
                wid = window.0,
                "Mach window request for a window the sender does not own"
            );
            return Err(MigError::BadArguments);
        }
        if let Some(limit) = self.over_window_limit(client, key, &call) {
            peer_warn!(
                self,
                client,
                "window limit",
                cid = client.0,
                pid = pid.0,
                wid = window.0,
                limit,
                "window request refused: over a limit"
            );
            return reply(failure);
        }
        self.checked_window_call(client, key, pid, call, fx)
    }

    /// Carry out a window request that passed the checks of [`Self::window_call`]. `key` is the window it names.
    fn checked_window_call(
        &mut self,
        client: ConnectionId,
        key: WindowKey,
        pid: Pid,
        call: WindowCall,
        fx: &mut Effects,
    ) -> Answer {
        use WindowCall as W;
        match call {
            W::Create(request) => self.create_client_window(client, pid, request, fx),
            W::Shape(request) => self.shape_from_region(key, &request, fx),
            W::OpaqueShape(request) => {
                self.set_on_window(key, |mach| mach.opaque_shape = request.shape);
                reply(done::<SetWindowOpaqueShape>())
            }
            W::EventShape(request) => {
                self.set_on_window(key, |mach| mach.event_shape = request.shape);
                reply(done::<SetWindowEventShape>())
            }
            W::ShapeBounds(_) => {
                let win = self.server.window(key);
                let rect = win.map(|win| win.rect()).unwrap_or_default();
                reply(ReplyMessage::encode(&ShapeBoundsReply { rect }))
            }
            W::GetTransform(request) => window_transform(request, self.server.window(key)),
            W::SetTransform(request) => {
                let transform = WindowTransform {
                    options: request.options,
                    transform: request.transform,
                };
                let set = self
                    .server
                    .set_window_transform(key, request.placement, transform);
                match set {
                    Ok(changed) => fx.redraw |= changed,
                    // Big Sur logs it too, and answers nothing.
                    Err(error) => peer_warn!(
                        self,
                        client,
                        "window transform",
                        cid = client.0,
                        pid = pid.0,
                        wid = request.wid.0,
                        matrix = ?request.transform.to_array(),
                        %error,
                        "window transform refused"
                    ),
                }
                reply(done::<SetWindowTransform>())
            }
            W::SetAlpha(request) => {
                match request.duration.time() {
                    Some(duration) if !request.alpha.is_nan() => {
                        fx.redraw |= self.server.set_window_alpha(key, request.alpha, duration);
                    }
                    _ => peer_warn!(
                        self,
                        client,
                        "window alpha",
                        cid = client.0,
                        pid = pid.0,
                        wid = request.wid.0,
                        alpha = request.alpha,
                        duration_secs = request.duration.as_sent(),
                        "window alpha refused: the opacity or the duration is no usable number"
                    ),
                }
                reply(done::<SetWindowListAlpha>())
            }
            W::SetLevel(SetWindowLevel { wid, level }) => {
                self.apply_request(pid, ClientMessage::Level { wid, level }, fx);
                reply(done::<SetWindowLevel>())
            }
            W::GetLevel(_) => {
                let level = self
                    .server
                    .window(key)
                    .map_or(0, |win| i32::from(win.own_level()));
                words::<GetWindowLevel, _>([level.cast_unsigned()])
            }
            W::SetTags(_)
            | W::Terminate(_)
            | W::Order(_)
            | W::Commit(_)
            | W::Find(_)
            | W::RoutingRecords(_)
            | W::SnappingRects(_)
            | W::BlockOrdering(_)
            | W::MouseFocus(_) => unreachable!("handled in `window_call`"),
            W::GetTags(_) => {
                let tags = self
                    .server
                    .window(key)
                    .map_or(0, |win| win.tags().low_u64());
                words::<GetWindowTags, _>([tags as u32, (tags >> 32) as u32])
            }
            W::SetEventMask(request) => {
                self.set_on_window(key, |mach| mach.event_mask = request.mask);
                reply(done::<SetWindowEventMask>())
            }
            W::SetResolution(SetWindowResolution { wid, resolution }) => {
                let message = ClientMessage::WindowResolution { wid, resolution };
                self.apply_request(pid, message, fx);
                reply(done::<SetWindowResolution>())
            }
            W::GetResolution(_) => {
                let win = self.server.window(key);
                let resolution = win.map_or_else(|| PixelScale::new(1.0), |win| win.resolution());
                reply(ReplyMessage::encode(&ResolutionReply { resolution }))
            }
            W::SetHasAlpha(SetWindowHasAlpha { wid, has_alpha }) => {
                let opaque = !has_alpha;
                self.apply_request(pid, ClientMessage::WindowOpacity { wid, opaque }, fx);
                reply(done::<SetWindowHasAlpha>())
            }
            W::GetHasAlpha(_) => {
                let has_alpha = self.server.window(key).is_some_and(Window::has_alpha);
                reply(bool_reply::<GetWindowHasAlpha>(has_alpha))
            }
            // Provisional: 4 in 12 of 12 recorded replies.
            W::GetDepth(_) => words::<GetWindowDepth, _>([4]),
            W::IsOrderedIn(_) => {
                // The window's ordered state, not whether it is drawn: a window fading out is still drawn and not ordered in.
                let ordered = self.server.window(key).is_some_and(Window::is_ordered_in);
                reply(bool_reply::<WindowIsOrderedIn>(ordered))
            }
            W::SetOneShot(request) => {
                self.set_on_window(key, |mach| mach.one_shot = request.one_shot);
                reply(done::<SetWindowIsOneShot>())
            }
            W::SetColorProfile(request) => {
                self.set_on_window(key, |mach| mach.color_space = request.color_space);
                reply(done::<SetWindowColorProfile>())
            }
            W::GetColorProfile(_) => {
                let attributes = self.mach_window(key);
                let space = attributes.map_or(DEFAULT_COLOR_SPACE, |mach| mach.color_space);
                words::<GetWindowColorProfile, _>([space.0])
            }
            W::EnableOcclusion(request) => {
                self.set_on_window(key, |mach| mach.occlusion_notifications = request.enable);
                // False in 8 of 8: nothing says the window is occluded, and nothing is notified yet.
                reply(bool_reply::<PackagesEnableWindowOcclusionNotifications>(
                    false,
                ))
            }
            // Provisional: the group is empty in 206 of 218 recorded replies (`goal27-mig-paired*`); in the other 12 it holds one
            // window, which is not the one asked about in the 6 of them whose region the recording kept (0x49 gives 0x4b,
            // 0x4a gives 0x4c). Which windows join a group is not known, so the answer is the empty group.
            W::MovementGroup(_) => reply(ReplyMessage::encode(&MovementGroupReply {
                windows: Vec::new(),
            })),
            W::OrderingGroup(_) => reply(ReplyMessage::encode(&OrderingGroupReply {
                windows: self.server.ordering_group(key),
            })),
            W::AddToOrderingGroup(request) => self.add_to_ordering_group(pid, request, fx),
            W::RemoveFromOrderingGroup(request) => {
                let message = ClientMessage::RemoveFromOrderingGroup { wid: request.wid };
                self.apply_request(pid, message, fx);
                reply(done::<RemoveWindowFromWindowOrderingGroup>())
            }
            W::SetProperty(request) => self.set_window_property(key, request, fx),
            W::Owner(request) => self.window_owner(request.wid),
            W::RightHolder(request) => {
                let owner = self.server.find_window(request.wid).map(Window::owner);
                right_holder(request.right, owner)
            }
            // Provisional: all ones in 2 of 2 replies, which reads as "no managed display".
            W::ManagedDisplay(_) => words::<CopyManagedDisplayForWindow, _>([u32::MAX; 4]),
            W::MoveOnSeed(request) => {
                // As the overlay's SLSMoveWindowOnMatchingDisplayChangedSeed: move, and only while the seed is current.
                let seeds = self.display_description.seeds(self.server.display());
                if request.seed == seeds.changed {
                    let (wid, origin) = (request.wid, request.point);
                    self.apply_request(pid, ClientMessage::Move { wid, origin }, fx);
                }
                reply(done::<MoveWindowOnMatchingDisplayChangedSeed>())
            }
            W::ShadowParameters(r) => {
                self.set_on_window(key, |mach| {
                    mach.shadow_parameters = [r.w0, r.w1, r.w2, r.w3, r.w4, r.w5, r.w6];
                });
                reply(done::<SetWindowShadowParametersWithStretch>())
            }
            W::ActiveShadow(request) => {
                self.set_on_window(key, |mach| mach.active_shadow = request.active);
                reply(done::<WindowSetActiveShadowLegacy>())
            }
            W::KeyAppearance(request) => {
                self.set_on_window(key, |mach| mach.key_appearance = request.key);
                reply(done::<SetWindowHasKeyAppearance>())
            }
            W::MainAppearance(request) => {
                self.set_on_window(key, |mach| mach.main_appearance = request.main);
                reply(done::<SetWindowHasMainAppearance>())
            }
            W::ShadowProperties(request) => {
                self.set_on_window(key, |mach| mach.shadow_properties = request.plist);
                reply(done::<WindowSetShadowProperties>())
            }
            W::CornerMask(request) => {
                self.set_on_window(key, |mach| {
                    mach.corner_mask = Some((request.parameters, request.mask))
                });
                reply(done::<SetWindowCornerMask>())
            }
            W::TrustedForObscuring(request) => {
                self.set_on_window(key, |mach| mach.trusted_for_obscuring = request.trusted);
                reply(done::<WindowSetTrustedForObscuring>())
            }
            W::SetRegion(request) => {
                self.set_on_window(key, |mach| {
                    mach.regions.insert(request.name, request.region);
                });
                reply(done::<SetWindowRegionInline>())
            }
            W::DeleteRegion(request) => {
                self.set_on_window(key, |mach| {
                    mach.regions.remove(&request.name);
                });
                reply(done::<DeleteWindowRegion>())
            }
            // As the overlay's SLSOrderFrontConditionally: order the window in front whatever the event time, which is 0
            // at launch (docs/internals/events-and-menus.md); whether WindowServer skips
            // a stale one is not established.
            W::OrderFront(request) => {
                let message = ClientMessage::Order {
                    wid: request.wid,
                    place: OrderPlace::Above,
                    relative_to: WindowId::NONE,
                };
                self.apply_request(pid, message, fx);
                reply(done::<OrderFrontConditionally>())
            }
            // `SLSDoDeferredOrdering`, as the socket path's `DeferredOrdering`.
            W::DeferredOrdering(request) => {
                let wid = request.wid;
                self.apply_request(pid, ClientMessage::DeferredOrdering { wid }, fx);
                reply(done::<DoDeferredOrdering>())
            }
            W::Constraints(r) => {
                self.set_on_window(key, |mach| {
                    mach.constraints = [
                        r.w0, r.w1, r.w2, r.w3, r.w4, r.w5, r.w6, r.w7, r.w8, r.w9, r.w10, r.w11,
                    ];
                });
                reply(done::<PackagesSetWindowConstraints>())
            }
            W::MenuBars(request) => self.set_menu_bars(client, pid, &request, fx),
            // Provisional: nothing says what it reorders.
            W::Reorder(_) => reply(done::<ReorderWindows>()),
            W::DeleteProperty(request) => self.delete_window_property(key, &request, fx),
        }
    }

    /// `GetWindowSnappingRects2`, for any window of any process. A window that does not exist has the displays and no frame, as
    /// on Big Sur.
    fn snapping_rects(&self, request: &GetWindowSnappingRects2) -> Answer {
        let snap = |rect| SnappingRect {
            rect,
            edges: SnappingEdges::all(),
        };
        let rects = self.server.snapping_rects(request.wid);
        let rects = rects.into_iter().flatten().map(snap).collect();
        let desktop = self.server.desktop();
        let display = DesktopRect::new(0, 0, desktop.width, desktop.height);
        let bounds = self.server.find_window(request.wid).map(Window::rect);
        let answer = GetWindowSnappingRects2Reply::new(request, rects, vec![display], bounds);
        reply(ReplyMessage::encode(&answer))
    }

    /// Apply a message of the socket protocol for process `pid`, noting whether the screen changed.
    pub(super) fn apply_request(&mut self, pid: Pid, message: ClientMessage, fx: &mut Effects) {
        let changed = self.apply(pid, Seq::default(), message, fx);
        fx.redraw |= changed;
    }

    /// `SetWindowListTags`, on a list of windows: each one the sender owns is changed; if it owns none the request fails
    /// with `failure`, as an unknown window does. An empty list changes nothing and succeeds, as in the stub.
    fn set_window_list_tags(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: &SetWindowListTags,
        failure: Vec<u8>,
        fx: &mut Effects,
    ) -> Answer {
        let owned: Vec<WindowId> = request
            .windows
            .iter()
            .copied()
            .filter(|&wid| self.server.may_change_window(client, pid, wid))
            .collect();
        if owned.is_empty() && !request.windows.is_empty() {
            return reply(failure);
        }
        for wid in owned {
            let message = ClientMessage::WindowTags {
                wid,
                mask: request.tags,
                clear: request.clear,
            };
            self.apply_request(pid, message, fx);
        }
        reply(done::<SetWindowListTags>())
    }

    /// `TerminateWindow`, as the socket path's `Release`. It succeeds and does nothing for a window that is not the
    /// sender's or does not exist.
    fn terminate_window(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        wid: WindowId,
        fx: &mut Effects,
    ) -> Answer {
        if self.server.may_change_window(client, pid, wid) {
            self.apply_request(pid, ClientMessage::Release { wid }, fx);
        } else {
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                "TerminateWindow for no window of the sender's"
            );
        }
        reply(done::<TerminateWindow>())
    }

    /// `CreateWindow`: a window of the sender's, with the page its state goes in.
    fn create_client_window(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: CreateWindow,
        fx: &mut Effects,
    ) -> Answer {
        // The initial shape's unit is not established by the recordings (empty, 1x1 or 1280x24, at 0 0); like the overlay's
        // `SLSNewWindow`, which takes the bounds of its region as the frame, it is read as desktop points.
        let rect = request
            .shape
            .cast_unit::<Desktop>()
            .bounds()
            .map_or_else(DesktopRect::default, DesktopRect::from_box);
        let Some((wid, changed)) =
            self.server
                .create_window_ordered_out(client, pid, rect, request.backing, fx)
        else {
            return reply(status_reply(CreateWindow::ID, ReturnCode::CG_FAILURE));
        };
        fx.redraw |= changed;
        // Whether a new window has an alpha channel depends on `CreateWindow`'s flags word. The four recordings hold 80
        // windows: 40 made with 0x94 (has alpha, every one), 8 with 0x20d (no alpha, every one; each app then calls
        // `SetWindowHasAlpha(1)`), and 32 with 0, whose has-alpha nobody asked. No rule over the bits follows from
        // two values, so exactly these two are modelled and any other word keeps the default (no alpha).
        if request.flags == CREATE_FLAGS_WITH_ALPHA {
            let opaque = false;
            self.apply_request(pid, ClientMessage::WindowOpacity { wid, opaque }, fx);
        }
        if request.tags != WindowTags::default() {
            let message = ClientMessage::WindowTags {
                wid,
                mask: request.tags,
                clear: false,
            };
            self.apply_request(pid, message, fx);
        }
        // The window's state page stays read-write: nothing known says the client only reads it (unlike the
        // event and display pages), so it keeps the access the relay always gave.
        let Some(state) =
            self.new_memory(client, WINDOW_STATE_PAGE_SIZE, MemoryAccess::ReadWrite, fx)
        else {
            return Err(MigError::BadArguments);
        };
        if let Some(kept) = self.window_state((pid, wid)) {
            kept.state_page = Some(state);
        }
        reply(ReplyMessage::encode(&CreateWindowReply {
            state,
            wid,
            connection: client,
            unknown: 0x3_0007,
            one: 1,
            color_space: DEFAULT_COLOR_SPACE,
        }))
    }

    /// `ShapeWindow`. The region is in window coordinates (every recorded Calculator region starts at 0 0): a shape sets the
    /// size and keeps the origin, which `MoveWindowOnMatchingDisplayChangedSeed` sets.
    fn shape_from_region(
        &mut self,
        key: WindowKey,
        request: &ShapeWindow,
        fx: &mut Effects,
    ) -> Answer {
        // The frame the shape would have at the window's current origin: window-local points to desktop points.
        let origin = self
            .server
            .window(key)
            .map_or_else(DesktopPoint::default, |win| win.rect().origin);
        // A corner that does not fit in desktop points is refused as bad arguments, changing nothing.
        let rect = match request.shape.bounds() {
            None => DesktopRect::default(),
            Some(bounds) => {
                DesktopRect::from_window_box(bounds, origin).ok_or(MigError::BadArguments)?
            }
        };
        let message = ClientMessage::Shape {
            wid: request.wid,
            rect,
            keep_origin: true,
        };
        self.apply_request(key.0, message, fx);
        reply(done::<ShapeWindow>())
    }

    /// `SetWindowProperty`: keep the property, and act on the title and the fade ones.
    fn set_window_property(
        &mut self,
        key: WindowKey,
        request: SetWindowProperty,
        fx: &mut Effects,
    ) -> Answer {
        tracing::debug!(wid = request.wid.0, key = %request.key, "SetWindowProperty");
        match (request.key.as_str(), &request.value) {
            ("kCGSWindowTitle", PropertyValue::String(title)) => {
                let message = ClientMessage::Title {
                    wid: request.wid,
                    title: title.clone(),
                };
                self.apply_request(key.0, message, fx);
            }
            (name, value) => {
                let flag = if let PropertyValue::Bool(flag) = value {
                    Some(*flag)
                } else {
                    None
                };
                let seconds = if let PropertyValue::Real(real) = value {
                    Some(*real)
                } else {
                    None
                };
                if let Some(property) = FadeProperty::from_property(name, flag, seconds) {
                    let message = ClientMessage::WindowFade {
                        wid: request.wid,
                        property,
                    };
                    self.apply_request(key.0, message, fx);
                }
            }
        }
        self.set_on_window(key, |mach| {
            mach.properties.insert(request.key, request.value);
        });
        reply(done::<SetWindowProperty>())
    }

    /// `DeleteWindowProperty`. Deleting a property the server acts on puts that state back to its default through the
    /// setter's own function.
    fn delete_window_property(
        &mut self,
        key: WindowKey,
        request: &DeleteWindowProperty,
        fx: &mut Effects,
    ) -> Answer {
        tracing::debug!(wid = request.wid.0, key = %request.key, "DeleteWindowProperty");
        let reset = match request.key.as_str() {
            "kCGSWindowTitle" => Some(ClientMessage::Title {
                wid: request.wid,
                title: String::new(),
            }),
            "FadeOnOrderOut" => Some(ClientMessage::WindowFade {
                wid: request.wid,
                property: FadeProperty::OnOrderOut(false),
            }),
            "FadeDuration" => Some(ClientMessage::WindowFade {
                wid: request.wid,
                property: FadeProperty::Duration(Duration::ZERO),
            }),
            _ => None,
        };
        if let Some(message) = reset {
            self.apply_request(key.0, message, fx);
        }
        self.set_on_window(key, |mach| {
            mach.properties.remove(&request.key);
        });
        reply(done::<DeleteWindowProperty>())
    }

    /// `GetWindowOwner`: the connection that owns a window.
    fn window_owner(&self, wid: WindowId) -> Answer {
        match self.server.find_window(wid) {
            Some(win) => words::<GetWindowOwner, _>(owner_words(win.owner())),
            None => reply(status_reply(GetWindowOwner::ID, ReturnCode::CG_FAILURE)),
        }
    }

    /// The limit (see [`crate::limits`]) that a request would pass, if any.
    fn over_window_limit(
        &self,
        client: ConnectionId,
        key: WindowKey,
        call: &WindowCall,
    ) -> Option<&'static str> {
        use crate::limits::{
            MAX_BLOB_BYTES, MAX_NAMED_REGIONS_PER_WINDOW, MAX_PROPERTIES_PER_CONNECTION,
            MAX_PROPERTIES_PER_WINDOW, MAX_PROPERTY_BYTES,
        };
        use WindowCall as W;
        let region_bytes = |region: &sugarplum_mig::formats::region::Region<
            sugarplum_models::WindowLocal,
        >| { region.encode().len() };
        let mach = self.mach_window(key);
        match call {
            W::SetProperty(request) => {
                let size = match &request.value {
                    PropertyValue::Other(plist) => plist.len(),
                    PropertyValue::String(text) => text.len(),
                    PropertyValue::Bool(_) | PropertyValue::Real(_) => 8,
                };
                let held = mach.map_or(0, |mach| mach.properties.len());
                let new = mach.is_none_or(|mach| !mach.properties.contains_key(&request.key));
                let on_connection: usize = self
                    .windows
                    .values()
                    .filter(|state| state.owner == client)
                    .map(|state| state.attributes.properties.len())
                    .sum();
                if size > MAX_PROPERTY_BYTES {
                    Some("property value bytes")
                } else if new && held >= MAX_PROPERTIES_PER_WINDOW {
                    Some("properties per window")
                } else if new && on_connection >= MAX_PROPERTIES_PER_CONNECTION {
                    Some("properties per connection")
                } else {
                    None
                }
            }
            W::SetRegion(request) => {
                let new = mach.is_none_or(|mach| !mach.regions.contains_key(&request.name));
                let held = mach.map_or(0, |mach| mach.regions.len());
                if region_bytes(&request.region) > MAX_BLOB_BYTES {
                    Some("region bytes")
                } else if new && held >= MAX_NAMED_REGIONS_PER_WINDOW {
                    Some("named regions per window")
                } else {
                    None
                }
            }
            W::Shape(request) => {
                (region_bytes(&request.shape) > MAX_BLOB_BYTES).then_some("shape bytes")
            }
            W::OpaqueShape(request) => {
                (region_bytes(&request.shape) > MAX_BLOB_BYTES).then_some("shape bytes")
            }
            W::EventShape(request) => {
                (region_bytes(&request.shape) > MAX_BLOB_BYTES).then_some("shape bytes")
            }
            W::ShadowProperties(request) => {
                (request.plist.len() > MAX_BLOB_BYTES).then_some("shadow properties bytes")
            }
            W::CornerMask(request) => (request.parameters.len().saturating_add(request.mask.len())
                > MAX_BLOB_BYTES)
                .then_some("corner mask bytes"),
            _ => None,
        }
    }

    /// Change what only Apple's SkyLight sets on a window.
    fn set_on_window(&mut self, key: WindowKey, change: impl FnOnce(&mut MachWindow)) {
        if let Some(state) = self.window_state(key) {
            change(&mut state.attributes);
        }
    }
}

/// The window a request names, for the requests that [`MachWindowServer::window_call`] looks one up for.
const fn named_window(call: &WindowCall) -> WindowId {
    use WindowCall as W;
    match call {
        W::Create(_)
        | W::Reorder(_)
        | W::MenuBars(_)
        | W::SetTags(_)
        | W::Terminate(_)
        | W::Order(_)
        | W::Commit(_)
        | W::Find(_)
        | W::RoutingRecords(_)
        | W::SnappingRects(_)
        | W::BlockOrdering(_)
        | W::MouseFocus(_) => WindowId::NONE,
        W::TrustedForObscuring(r) => r.wid,
        W::Shape(r) => r.wid,
        W::OpaqueShape(r) => r.wid,
        W::EventShape(r) => r.wid,
        W::ShapeBounds(r) => r.wid,
        W::GetTransform(r) => r.wid,
        W::SetTransform(r) => r.wid,
        W::SetAlpha(r) => r.wid,
        W::SetLevel(r) => r.wid,
        W::GetLevel(r) => r.wid,
        W::GetTags(r) => r.wid,
        W::SetEventMask(r) => r.wid,
        W::SetResolution(r) => r.wid,
        W::GetResolution(r) => r.wid,
        W::SetHasAlpha(r) => r.wid,
        W::GetHasAlpha(r) => r.wid,
        W::GetDepth(r) => r.wid,
        W::IsOrderedIn(r) => r.wid,
        W::SetOneShot(r) => r.wid,
        W::SetColorProfile(r) => r.wid,
        W::GetColorProfile(r) => r.wid,
        W::EnableOcclusion(r) => r.wid,
        W::MovementGroup(r) => r.wid,
        W::OrderingGroup(r) => r.wid,
        W::AddToOrderingGroup(r) => r.wid,
        W::RemoveFromOrderingGroup(r) => r.wid,
        W::SetProperty(r) => r.wid,
        W::DeleteProperty(r) => r.wid,
        W::Owner(r) => r.wid,
        W::RightHolder(r) => r.wid,
        W::ManagedDisplay(r) => r.wid,
        W::MoveOnSeed(r) => r.wid,
        W::ShadowParameters(r) => r.wid,
        W::ActiveShadow(r) => r.wid,
        W::KeyAppearance(r) => r.wid,
        W::MainAppearance(r) => r.wid,
        W::ShadowProperties(r) => r.wid,
        W::CornerMask(r) => r.wid,
        W::SetRegion(r) => r.wid,
        W::DeleteRegion(r) => r.wid,
        W::OrderFront(r) => r.wid,
        W::Constraints(r) => r.wid,
        W::DeferredOrdering(r) => r.wid,
    }
}

/// The words of a `GetWindowOwner` reply: the owner, the caller's access bits and the window's sharing state. The last two
/// are the recorded constants (docs/reference/windowserver-mig/windows.md, "GetWindowOwner"): no sharing state is kept.
const fn owner_words(owner: ConnectionId) -> [u32; 3] {
    [owner.0, 0x1_0000, 1]
}

/// The answer to `GetWindowRightHolder` for a window of `owner`: no right is ever given to another connection here, so the
/// owner has them all.
fn right_holder(right: WindowRight, owner: Option<ConnectionId>) -> Answer {
    match owner.filter(|_| right.is_known()) {
        Some(owner) => words::<GetWindowRightHolder, _>([owner.0]),
        None => reply(status_reply(
            GetWindowRightHolder::ID,
            ReturnCode::CG_FAILURE,
        )),
    }
}

/// The answer to `GetWindowTransform` for `win`, or for a window at the desktop's origin that has no transforms. A placement
/// that has none is answered with the identity.
fn window_transform(request: GetWindowTransform, win: Option<&Window>) -> Answer {
    let answer = if request.placement == TransformPlacement::MAIN {
        let main = win.map_or_else(Transform2D::identity, Window::main_transform);
        WindowTransformReply::Main(main.cast())
    } else {
        let stored = win.and_then(|win| win.transform(request.placement));
        WindowTransformReply::Stored {
            options: stored.map_or(0, |held| held.options),
            transform: stored.map_or_else(Transform2D::identity, |held| held.transform),
        }
    };
    reply(ReplyMessage::encode(&answer))
}

/// Whether a request only reads a window. The getters answer for any window of any process, as SkyLight's do; everything
/// else needs the sender to own it.
const fn is_getter(call: &WindowCall) -> bool {
    use WindowCall as W;
    matches!(
        call,
        W::ShapeBounds(_)
            | W::GetTransform(_)
            | W::GetLevel(_)
            | W::GetTags(_)
            | W::GetResolution(_)
            | W::GetHasAlpha(_)
            | W::GetDepth(_)
            | W::IsOrderedIn(_)
            | W::GetColorProfile(_)
            | W::MovementGroup(_)
            | W::OrderingGroup(_)
            | W::Owner(_)
            | W::RightHolder(_)
            | W::ManagedDisplay(_)
    )
}

/// The message id of a decoded request, for the status a refusal answers with.
fn request_id(call: &WindowCall) -> sugarplum_models::MessageId {
    // The request's header says it; every typed request encodes with its own id.
    sugarplum_mig::message::Message::parse(&call.encode())
        .map_or(sugarplum_models::MessageId(0), |message| message.header.id)
}
