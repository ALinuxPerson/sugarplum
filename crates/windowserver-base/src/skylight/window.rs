//! Apple's window routines.
//!
//! Each handler checks that the client may do what it asks and calls the method of
//! [`WindowServer`] that does it, or reads the window's state. What nothing acts on is
//! stored in the window's [`WindowAttributes`], so a getter returns what was set.

pub(super) mod helpers;
mod ordering;

use std::time::Duration;

use sugarplum_models::{
    ConnectionId, Desktop, DesktopPoint, DesktopRect, MemoryAccess, OrderPlace, Pid, PixelScale,
    ReturnCode, WindowId, WindowLevel, WindowTags,
};
use sugarplum_skylight_protocol::connection::bool_reply;
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::window::{
    BlockWindowOrdering, CopyManagedDisplayForWindow, CreateWindow, CreateWindowReply,
    DeleteWindowProperty, DeleteWindowRegion, DoDeferredOrdering, GetWindowColorProfile,
    GetWindowDepth, GetWindowHasAlpha, GetWindowLevel, GetWindowOwner, GetWindowSnappingRects2,
    GetWindowSnappingRects2Reply, GetWindowTags, MoveWindowOnMatchingDisplayChangedSeed,
    MovementGroupReply, OrderFrontConditionally, OrderingGroupReply,
    PackagesEnableWindowOcclusionNotifications, PackagesSetWindowConstraints, PropertyValue,
    RemoveWindowFromWindowOrderingGroup, ReorderWindows, ResolutionReply, SetMouseFocusWindow,
    SetWindowColorProfile, SetWindowCornerMask, SetWindowEventMask, SetWindowEventShape,
    SetWindowHasAlpha, SetWindowHasKeyAppearance, SetWindowHasMainAppearance, SetWindowIsOneShot,
    SetWindowLevel, SetWindowListAlpha, SetWindowListTags, SetWindowOpaqueShape, SetWindowProperty,
    SetWindowRegionInline, SetWindowResolution, SetWindowShadowParametersWithStretch,
    SetWindowTransform, ShapeBoundsReply, ShapeWindow, SnappingEdges, SnappingRect,
    TerminateWindow, WINDOW_STATE_PAGE_SIZE, WindowCall, WindowIsOrderedIn,
    WindowSetActiveShadowLegacy, WindowSetShadowProperties, WindowSetTrustedForObscuring, done,
};

use crate::limits::MAX_WINDOWS_PER_CONNECTION;
use crate::skylight::helpers::{Answer, reply, words};
use crate::skylight::window::helpers::{
    CREATE_FLAGS_WITH_ALPHA, fade_duration, is_getter, named_window, owner_words, request_id,
    right_holder, window_transform,
};
use crate::window::DEFAULT_COLOR_SPACE;
use crate::{Backings, Outgoing, Window, WindowKey, WindowServer, WindowTransform};

impl<B: Backings> WindowServer<B> {
    /// Check a window request and carry it out.
    pub(crate) fn window_call(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        call: WindowCall,
        fx: &mut Outgoing,
    ) -> Answer {
        use WindowCall as W;
        let id = request_id(&call);
        if let W::DeferredOrdering(request) = &call {
            // Apple's server brings the window to the front if `force` is set or the event number is newer than the last one
            // it handled, then activates the process if `activate` is set (docs/internals/windowserver-mig.md, "Smaller
            // routines"). Ours completes the pending click only and does not act on the two flags.
            tracing::debug!(
                pid = pid.0,
                wid = request.wid.0,
                psn = %request.psn,
                force = request.force,
                activate = request.activate,
                event_time_ns = request.event_time.as_nanos(),
                event_number = request.event_number,
                activation_number = request.activation_number,
                "deferred ordering"
            );
        }
        // The status of a request that names no window of this server: nothing changes.
        let failure = status_reply(id, ReturnCode::CG_FAILURE);
        // The requests that name no window, or that have an answer of their own for one the sender may not change.
        match &call {
            W::SetTags(request) => {
                return self.set_window_list_tags(client, pid, request, failure);
            }
            W::Terminate(request) => return self.terminate_window(client, pid, request.wid, fx),
            W::Order(request) => return self.answer_order_window(client, pid, *request, fx),
            W::Commit(request) => return self.commit_transaction(client, pid, request, fx),
            W::Find(request) => return self.find_window_at(*request),
            W::RoutingRecords(request) => return self.routing_records_at(*request),
            W::SnappingRects(request) => return self.answer_snapping_rects(request),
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
        let existing = self.find_window(window).map(|win| win.key());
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
                        let owner = self.menu_bar_owner().unwrap_or_default();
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
        if names_a_window && !getter && !self.may_change_window(client, pid, window) {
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
        fx: &mut Outgoing,
    ) -> Answer {
        use WindowCall as W;
        match call {
            W::Create(request) => self.create_client_window(client, pid, request, fx),
            W::Shape(request) => self.shape_from_region(key, &request, fx),
            W::OpaqueShape(request) => {
                self.set_on_window(key, |attributes| attributes.opaque_shape = request.shape);
                reply(done::<SetWindowOpaqueShape>())
            }
            W::EventShape(request) => {
                self.set_on_window(key, |attributes| attributes.event_shape = request.shape);
                reply(done::<SetWindowEventShape>())
            }
            W::ShapeBounds(_) => {
                let win = self.window(key);
                let rect = win.map(|win| win.rect()).unwrap_or_default();
                reply(ReplyMessage::encode(&ShapeBoundsReply { rect }))
            }
            W::GetTransform(request) => window_transform(request, self.window(key)),
            W::SetTransform(request) => {
                let transform = WindowTransform {
                    options: request.options,
                    transform: request.transform,
                };
                let set = self.set_window_transform(key, request.placement, transform);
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
                        fx.redraw |= self.set_window_alpha(key, request.alpha, duration);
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
            W::SetLevel(SetWindowLevel { level, .. }) => {
                self.set_window_level(key, level, fx);
                self.tell_clients(fx);
                reply(done::<SetWindowLevel>())
            }
            W::GetLevel(_) => {
                let level = self.window(key).map_or(0, |win| i32::from(win.own_level()));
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
                let tags = self.window(key).map_or(0, |win| win.tags().low_u64());
                words::<GetWindowTags, _>([tags as u32, (tags >> 32) as u32])
            }
            W::SetEventMask(request) => {
                self.set_on_window(key, |attributes| attributes.event_mask = request.mask);
                reply(done::<SetWindowEventMask>())
            }
            W::SetResolution(SetWindowResolution { resolution, .. }) => {
                self.set_window_resolution(key, resolution, fx);
                self.tell_clients(fx);
                reply(done::<SetWindowResolution>())
            }
            W::GetResolution(_) => {
                let win = self.window(key);
                let resolution = win.map_or_else(|| PixelScale::new(1.0), |win| win.resolution());
                reply(ReplyMessage::encode(&ResolutionReply { resolution }))
            }
            W::SetHasAlpha(SetWindowHasAlpha { has_alpha, .. }) => {
                self.set_window_opaque(key, !has_alpha);
                reply(done::<SetWindowHasAlpha>())
            }
            W::GetHasAlpha(_) => {
                let has_alpha = self.window(key).is_some_and(Window::has_alpha);
                reply(bool_reply::<GetWindowHasAlpha>(has_alpha))
            }
            // Provisional: 4 in 12 of 12 recorded replies.
            W::GetDepth(_) => words::<GetWindowDepth, _>([4]),
            W::IsOrderedIn(_) => {
                // The window's ordered state, not whether it is drawn: a window fading out is still drawn and not ordered in.
                let ordered = self.window(key).is_some_and(Window::is_ordered_in);
                reply(bool_reply::<WindowIsOrderedIn>(ordered))
            }
            W::SetOneShot(request) => {
                self.set_on_window(key, |attributes| attributes.one_shot = request.one_shot);
                reply(done::<SetWindowIsOneShot>())
            }
            W::SetColorProfile(request) => {
                self.set_on_window(key, |attributes| {
                    attributes.color_space = request.color_space
                });
                reply(done::<SetWindowColorProfile>())
            }
            W::GetColorProfile(_) => {
                let win = self.window(key);
                let space = win.map_or(DEFAULT_COLOR_SPACE, |win| win.attributes.color_space);
                words::<GetWindowColorProfile, _>([space.0])
            }
            W::EnableOcclusion(request) => {
                self.set_on_window(key, |attributes| {
                    attributes.occlusion_notifications = request.enable
                });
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
                windows: self.ordering_group(key),
            })),
            W::AddToOrderingGroup(request) => self.answer_add_to_ordering_group(pid, request),
            W::RemoveFromOrderingGroup(_) => {
                self.remove_from_ordering_group(key);
                reply(done::<RemoveWindowFromWindowOrderingGroup>())
            }
            W::SetProperty(request) => self.set_window_property(key, request, fx),
            W::Owner(request) => self.window_owner(request.wid),
            W::RightHolder(request) => {
                let owner = self.find_window(request.wid).map(Window::owner);
                right_holder(request.right, owner)
            }
            // Provisional: all ones in 2 of 2 replies, which reads as "no managed display".
            W::ManagedDisplay(_) => words::<CopyManagedDisplayForWindow, _>([u32::MAX; 4]),
            W::MoveOnSeed(request) => {
                // A seed that is not the current one is of a display configuration that the client has not caught up with.
                let seeds = self.display_description.seeds(self.display());
                if request.seed == seeds.changed {
                    self.move_window(key, request.point, fx);
                    self.tell_clients(fx);
                }
                reply(done::<MoveWindowOnMatchingDisplayChangedSeed>())
            }
            W::ShadowParameters(r) => {
                self.set_on_window(key, |attributes| {
                    attributes.shadow_parameters = [r.w0, r.w1, r.w2, r.w3, r.w4, r.w5, r.w6];
                });
                reply(done::<SetWindowShadowParametersWithStretch>())
            }
            W::ActiveShadow(request) => {
                self.set_on_window(key, |attributes| attributes.active_shadow = request.active);
                reply(done::<WindowSetActiveShadowLegacy>())
            }
            W::KeyAppearance(request) => {
                self.set_on_window(key, |attributes| attributes.key_appearance = request.key);
                reply(done::<SetWindowHasKeyAppearance>())
            }
            W::MainAppearance(request) => {
                self.set_on_window(key, |attributes| attributes.main_appearance = request.main);
                reply(done::<SetWindowHasMainAppearance>())
            }
            W::ShadowProperties(request) => {
                self.set_on_window(key, |attributes| {
                    attributes.shadow_properties = request.plist
                });
                reply(done::<WindowSetShadowProperties>())
            }
            W::CornerMask(request) => {
                self.set_on_window(key, |attributes| {
                    attributes.corner_mask = Some((request.parameters, request.mask))
                });
                reply(done::<SetWindowCornerMask>())
            }
            W::TrustedForObscuring(request) => {
                self.set_on_window(key, |attributes| {
                    attributes.trusted_for_obscuring = request.trusted
                });
                reply(done::<WindowSetTrustedForObscuring>())
            }
            W::SetRegion(request) => {
                self.set_on_window(key, |attributes| {
                    attributes.regions.insert(request.name, request.region);
                });
                reply(done::<SetWindowRegionInline>())
            }
            W::DeleteRegion(request) => {
                self.set_on_window(key, |attributes| {
                    attributes.regions.remove(&request.name);
                });
                reply(done::<DeleteWindowRegion>())
            }
            // The window is ordered in front whatever the event time, which is 0
            // at launch (docs/internals/events-and-menus.md); whether WindowServer skips
            // a stale one is not established.
            W::OrderFront(_) => {
                self.order_window(key, OrderPlace::Above, WindowId::NONE, fx);
                self.tell_clients(fx);
                reply(done::<OrderFrontConditionally>())
            }
            W::DeferredOrdering(_) => {
                self.complete_pending_click(key, fx);
                self.tell_clients(fx);
                reply(done::<DoDeferredOrdering>())
            }
            W::Constraints(r) => {
                self.set_on_window(key, |attributes| {
                    attributes.constraints = [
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

    /// `SetWindowListTags`, on a list of windows: each one the sender owns is changed; if it owns none the request fails
    /// with `failure`, as an unknown window does. An empty list changes nothing and succeeds, as in the stub.
    fn set_window_list_tags(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: &SetWindowListTags,
        failure: Vec<u8>,
    ) -> Answer {
        let owned: Vec<WindowId> = request
            .windows
            .iter()
            .copied()
            .filter(|&wid| self.may_change_window(client, pid, wid))
            .collect();
        if owned.is_empty() && !request.windows.is_empty() {
            return reply(failure);
        }
        for wid in owned {
            self.set_window_tags((pid, wid), request.tags, request.clear);
        }
        reply(done::<SetWindowListTags>())
    }

    /// `TerminateWindow`. It succeeds and does nothing for a window that is not the
    /// sender's or does not exist.
    fn terminate_window(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        wid: WindowId,
        fx: &mut Outgoing,
    ) -> Answer {
        if self.may_change_window(client, pid, wid) {
            self.release_window((pid, wid), fx);
            self.tell_clients(fx);
        } else {
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                "TerminateWindow for no window of the sender's"
            );
        }
        reply(done::<TerminateWindow>())
    }

    /// `GetWindowSnappingRects2`, for any window of any process. A window that does not exist has the displays and no frame, as
    /// on Big Sur.
    fn answer_snapping_rects(&self, request: &GetWindowSnappingRects2) -> Answer {
        let snap = |rect| SnappingRect {
            rect,
            edges: SnappingEdges::all(),
        };
        let rects = self.snapping_rects(request.wid);
        let rects = rects.into_iter().flatten().map(snap).collect();
        let desktop = self.desktop();
        let display = DesktopRect::new(0, 0, desktop.width, desktop.height);
        let bounds = self.find_window(request.wid).map(Window::rect);
        let answer = GetWindowSnappingRects2Reply::new(request, rects, vec![display], bounds);
        reply(ReplyMessage::encode(&answer))
    }

    /// `CreateWindow`: a window of the sender's, with the page its state goes in.
    fn create_client_window(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: CreateWindow,
        fx: &mut Outgoing,
    ) -> Answer {
        // The initial shape's unit is not established by the recordings (empty, 1x1 or 1280x24, at 0 0). Its bounds are read as
        // the frame in desktop points.
        let rect = request
            .shape
            .cast_unit::<Desktop>()
            .bounds()
            .map_or_else(DesktopRect::default, DesktopRect::from_box);
        let created = if self.connection_windows(client) < MAX_WINDOWS_PER_CONNECTION {
            let created = self.create_window(client, pid, rect, fx);
            self.tell_clients(fx);
            created
        } else {
            None
        };
        let Some(wid) = created else {
            return reply(status_reply(CreateWindow::ID, ReturnCode::CG_FAILURE));
        };
        // Whether a new window has an alpha channel depends on `CreateWindow`'s flags word. The four recordings hold 80
        // windows: 40 made with 0x94 (has alpha, every one), 8 with 0x20d (no alpha, every one; each app then calls
        // `SetWindowHasAlpha(1)`), and 32 with 0, whose has-alpha nobody asked. No rule over the bits follows from
        // two values, so exactly these two are modelled and any other word keeps the default (no alpha).
        if request.flags == CREATE_FLAGS_WITH_ALPHA {
            self.set_window_opaque((pid, wid), false);
        }
        if request.tags != WindowTags::default() {
            self.set_window_tags((pid, wid), request.tags, false);
        }
        // The window's state page stays read-write: nothing known says the client only reads it (unlike the
        // event and display pages), so it keeps the access the relay always gave.
        let Some(state) =
            self.new_memory(client, WINDOW_STATE_PAGE_SIZE, MemoryAccess::ReadWrite, fx)
        else {
            return Err(MigError::BadArguments);
        };
        if let Some(win) = self.windows.get_mut((pid, wid)) {
            win.state_page = Some(state);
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
        fx: &mut Outgoing,
    ) -> Answer {
        // The frame the shape would have at the window's current origin: window-local points to desktop points.
        let origin = self
            .window(key)
            .map_or_else(DesktopPoint::default, |win| win.rect().origin);
        // A corner that does not fit in desktop points is refused as bad arguments, changing nothing.
        let rect = match request.shape.bounds() {
            None => DesktopRect::default(),
            Some(bounds) => {
                DesktopRect::from_window_box(bounds, origin).ok_or(MigError::BadArguments)?
            }
        };
        self.resize_window(key, rect.size, fx);
        self.tell_clients(fx);
        reply(done::<ShapeWindow>())
    }

    /// `SetWindowProperty`: keep the property, and act on the title and the fade ones.
    fn set_window_property(
        &mut self,
        key: WindowKey,
        request: SetWindowProperty,
        fx: &mut Outgoing,
    ) -> Answer {
        tracing::debug!(wid = request.wid.0, key = %request.key, "SetWindowProperty");
        match (request.key.as_str(), &request.value) {
            ("kCGSWindowTitle", PropertyValue::String(title)) => {
                self.change_title(key, title.clone(), fx);
            }
            // HIToolbox sets the two to 0.236 and true before it orders a menu out, and the second back to false after.
            ("FadeOnOrderOut", value) => {
                let fades = matches!(value, PropertyValue::Bool(true));
                self.set_fade_on_order_out(key, fades);
            }
            ("FadeDuration", PropertyValue::Real(seconds)) => {
                self.set_fade_duration(key, fade_duration(*seconds));
            }
            _ => {}
        }
        self.set_on_window(key, |attributes| {
            attributes.properties.insert(request.key, request.value);
        });
        reply(done::<SetWindowProperty>())
    }

    /// `GetWindowOwner`: the connection that owns a window.
    fn window_owner(&self, wid: WindowId) -> Answer {
        match self.find_window(wid) {
            Some(win) => words::<GetWindowOwner, _>(owner_words(win.owner())),
            None => reply(status_reply(GetWindowOwner::ID, ReturnCode::CG_FAILURE)),
        }
    }

    /// `DeleteWindowProperty`. Deleting a property the server acts on puts that state back to its default through the
    /// setter's own function.
    fn delete_window_property(
        &mut self,
        key: WindowKey,
        request: &DeleteWindowProperty,
        fx: &mut Outgoing,
    ) -> Answer {
        tracing::debug!(wid = request.wid.0, key = %request.key, "DeleteWindowProperty");
        match request.key.as_str() {
            "kCGSWindowTitle" => self.change_title(key, String::new(), fx),
            "FadeOnOrderOut" => self.set_fade_on_order_out(key, false),
            "FadeDuration" => self.set_fade_duration(key, Duration::ZERO),
            _ => {}
        }
        self.set_on_window(key, |attributes| {
            attributes.properties.remove(&request.key);
        });
        reply(done::<DeleteWindowProperty>())
    }
}
