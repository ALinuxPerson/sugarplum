//! Apple's window routines.
//!
//! Each handler checks that the client may do what it asks and calls the method of
//! [`WindowServer`] that does it, or reads the window's state. What nothing acts on is
//! stored in the window's [`WindowAttributes`], so a getter returns what was set.

mod handler;
mod helpers;
mod ordering;

use std::time::Duration;

use sugarplum_models::{
    ConnectionId, Desktop, DesktopPoint, DesktopRect, MemoryAccess, OrderPlace, Pid, PixelScale,
    ReturnCode, WindowId, WindowLevel, WindowTags,
};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::replies::{WordsReply, bool_reply, done};
use sugarplum_skylight_protocol::window::{
    BlockWindowOrdering, CopyManagedDisplayForWindow, CreateWindow, CreateWindowReply,
    DeleteWindowProperty, DeleteWindowRegion, DoDeferredOrdering, GetWindowColorProfile,
    GetWindowDepth, GetWindowHasAlpha, GetWindowLevel, GetWindowMovementGroup,
    GetWindowOrderingGroup, GetWindowOwner, GetWindowResolution, GetWindowRightHolder,
    GetWindowShapeBounds, GetWindowSnappingRects2, GetWindowSnappingRects2Reply, GetWindowTags,
    GetWindowTransform, MoveWindowOnMatchingDisplayChangedSeed, MovementGroupReply,
    OrderFrontConditionally, OrderingGroupReply, PackagesEnableWindowOcclusionNotifications,
    PackagesSetWindowConstraints, PropertyValue, RemoveWindowFromWindowOrderingGroup,
    ReorderWindows, ResolutionReply, SetMouseFocusWindow, SetWindowColorProfile,
    SetWindowCornerMask, SetWindowEventMask, SetWindowEventShape, SetWindowHasAlpha,
    SetWindowHasKeyAppearance, SetWindowHasMainAppearance, SetWindowIsOneShot, SetWindowLevel,
    SetWindowListAlpha, SetWindowListTags, SetWindowOpaqueShape, SetWindowProperty,
    SetWindowRegionInline, SetWindowResolution, SetWindowShadowParametersWithStretch,
    SetWindowTransform, ShapeBoundsReply, ShapeWindow, SnappingEdges, SnappingRect,
    TerminateWindow, WINDOW_STATE_PAGE_SIZE, WindowCall, WindowIsOrderedIn,
    WindowSetActiveShadowLegacy, WindowSetShadowProperties, WindowSetTrustedForObscuring,
};

use crate::limits::MAX_WINDOWS_PER_CONNECTION;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome, log_request, run};
use crate::skylight::helpers::{Answer as OldAnswer, reply};
use crate::skylight::window::handler::{Access, WindowHandler};
use crate::skylight::window::helpers::{
    CREATE_FLAGS_WITH_ALPHA, fade_duration, named_window, outcome, owner_words, request_id,
    right_holder, window_transform,
};
use crate::window::DEFAULT_COLOR_SPACE;
use crate::{Backings, Outgoing, Window, WindowKey, WindowServer, WindowTransform};

pub(super) fn window_call<B: Backings>(call: WindowCall, cx: &mut Cx<'_, B>) -> OldAnswer {
    use WindowCall as W;
    Ok(match call {
        W::SetTags(request) => run(request, cx),
        W::Terminate(request) => run(request, cx),
        W::Order(request) => run(request, cx),
        W::Commit(request) => run(request, cx),
        W::Find(request) => run(request, cx),
        W::RoutingRecords(request) => run(request, cx),
        W::SnappingRects(request) => run(request, cx),
        W::BlockOrdering(request) => run(request, cx),
        W::MouseFocus(request) => run(request, cx),
        W::Create(request) => run(request, cx),
        W::ShapeBounds(request) => run(request, cx),
        W::GetTransform(request) => run(request, cx),
        W::GetLevel(request) => run(request, cx),
        W::GetTags(request) => run(request, cx),
        W::GetResolution(request) => run(request, cx),
        W::GetHasAlpha(request) => run(request, cx),
        W::GetDepth(request) => run(request, cx),
        W::IsOrderedIn(request) => run(request, cx),
        W::GetColorProfile(request) => run(request, cx),
        W::MovementGroup(request) => run(request, cx),
        W::OrderingGroup(request) => run(request, cx),
        W::AddToOrderingGroup(request) => run(request, cx),
        W::RemoveFromOrderingGroup(request) => run(request, cx),
        W::Owner(request) => run(request, cx),
        W::RightHolder(request) => run(request, cx),
        W::ManagedDisplay(request) => run(request, cx),
        W::MenuBars(request) => run(request, cx),
        W::Reorder(request) => run(request, cx),
        call => {
            log_request(request_id(&call), cx, outcome(&call));
            return cx.server.set_window_call(cx.client, cx.pid, call, cx.fx);
        }
    })
}

impl<B: Backings> WindowServer<B> {
    /// Check a request that changes a window and carry it out.
    fn set_window_call(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        call: WindowCall,
        fx: &mut Outgoing,
    ) -> OldAnswer {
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
        let window = named_window(&call);
        // A window that does not exist, window 0 included, is answered with 1000 and nothing changes.
        if self.find_window(window).is_none() {
            tracing::debug!(
                pid = pid.0,
                wid = window.0,
                id = id.0,
                "Mach window request for no window"
            );
            return reply(status_reply(id, ReturnCode::CG_FAILURE));
        }
        let key = (pid, window);
        if !self.may_change_window(client, pid, window) {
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
            return reply(status_reply(id, ReturnCode::CG_FAILURE));
        }
        self.checked_window_call(client, key, pid, call, fx)
    }

    /// Carry out a window request that passed the checks of [`Self::set_window_call`]. `key` is the window it names.
    fn checked_window_call(
        &mut self,
        client: ConnectionId,
        key: WindowKey,
        pid: Pid,
        call: WindowCall,
        fx: &mut Outgoing,
    ) -> OldAnswer {
        use WindowCall as W;
        match call {
            W::Shape(request) => self.shape_from_region(key, &request, fx),
            W::OpaqueShape(request) => {
                self.set_on_window(key, |attributes| attributes.opaque_shape = request.shape);
                reply(done::<SetWindowOpaqueShape>())
            }
            W::EventShape(request) => {
                self.set_on_window(key, |attributes| attributes.event_shape = request.shape);
                reply(done::<SetWindowEventShape>())
            }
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
            W::SetEventMask(request) => {
                self.set_on_window(key, |attributes| attributes.event_mask = request.mask);
                reply(done::<SetWindowEventMask>())
            }
            W::SetResolution(SetWindowResolution { resolution, .. }) => {
                self.set_window_resolution(key, resolution, fx);
                self.tell_clients(fx);
                reply(done::<SetWindowResolution>())
            }
            W::SetHasAlpha(SetWindowHasAlpha { has_alpha, .. }) => {
                self.set_window_opaque(key, !has_alpha);
                reply(done::<SetWindowHasAlpha>())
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
            W::EnableOcclusion(request) => {
                self.set_on_window(key, |attributes| {
                    attributes.occlusion_notifications = request.enable
                });
                // False in 8 of 8: nothing says the window is occluded, and nothing is notified yet.
                reply(bool_reply::<PackagesEnableWindowOcclusionNotifications>(
                    false,
                ))
            }
            W::SetProperty(request) => self.set_window_property(key, request, fx),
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
            W::DeleteProperty(request) => self.delete_window_property(key, &request, fx),
            _ => unreachable!("answered by its own handler"),
        }
    }

    /// `ShapeWindow`. The region is in window coordinates (every recorded Calculator region starts at 0 0): a shape sets the
    /// size and keeps the origin, which `MoveWindowOnMatchingDisplayChangedSeed` sets.
    fn shape_from_region(
        &mut self,
        key: WindowKey,
        request: &ShapeWindow,
        fx: &mut Outgoing,
    ) -> OldAnswer {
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
    ) -> OldAnswer {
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

    /// `DeleteWindowProperty`. Deleting a property the server acts on puts that state back to its default through the
    /// setter's own function.
    fn delete_window_property(
        &mut self,
        key: WindowKey,
        request: &DeleteWindowProperty,
        fx: &mut Outgoing,
    ) -> OldAnswer {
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

/// On a list of windows: each one the sender may change is changed; if there is none the request fails, as for an unknown
/// window. An empty list changes nothing and succeeds, as in the stub.
impl Handler for SetWindowListTags {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let owned: Vec<WindowId> = self
            .windows
            .iter()
            .copied()
            .filter(|&wid| cx.server.may_change_window(cx.client, cx.pid, wid))
            .collect();
        if owned.is_empty() && !self.windows.is_empty() {
            return Err(ReturnCode::CG_FAILURE);
        }
        for wid in owned {
            cx.server
                .set_window_tags((cx.pid, wid), self.tags, self.clear);
        }
        Ok(())
    }
}

/// It succeeds and does nothing for a window that is not the sender's or does not exist.
impl Handler for TerminateWindow {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if cx.server.may_change_window(cx.client, cx.pid, self.wid) {
            cx.server.release_window((cx.pid, self.wid), cx.fx);
            cx.server.tell_clients(cx.fx);
        } else {
            tracing::debug!(
                pid = cx.pid.0,
                wid = self.wid.0,
                "TerminateWindow for no window of the sender's"
            );
        }
        Ok(())
    }
}

/// For any window of any process. A window that does not exist has the displays and no frame, as on Big Sur.
impl Handler for GetWindowSnappingRects2 {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let snap = |rect| SnappingRect {
            rect,
            edges: SnappingEdges::all(),
        };
        let rects = cx.server.snapping_rects(self.wid);
        let rects = rects.into_iter().flatten().map(snap).collect();
        let desktop = cx.server.desktop();
        let display = DesktopRect::new(0, 0, desktop.width, desktop.height);
        let bounds = cx.server.find_window(self.wid).map(Window::rect);
        Ok(GetWindowSnappingRects2Reply::new(
            &self,
            rects,
            vec![display],
            bounds,
        ))
    }
}

/// Apple's server compares the number with a counter of the orderings it did. There is none here, so nothing is ever held
/// back.
impl Handler for BlockWindowOrdering {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if self.number != 0 {
            tracing::debug!(
                pid = cx.pid.0,
                number = self.number,
                "BlockWindowOrdering: not acted on"
            );
        }
        Ok(WordsReply::new([0]))
    }
}

impl Handler for SetMouseFocusWindow {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(
            pid = cx.pid.0,
            wid = self.wid.0,
            "SetMouseFocusWindow: not acted on"
        );
        Ok(())
    }
}

/// A window of the sender's, with the page its state goes in.
impl Handler for CreateWindow {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        // The initial shape's unit is not established by the recordings (empty, 1x1 or 1280x24, at 0 0). Its bounds are read as
        // the frame in desktop points.
        let rect = self
            .shape
            .cast_unit::<Desktop>()
            .bounds()
            .map_or_else(DesktopRect::default, DesktopRect::from_box);
        let created = if cx.server.connection_windows(cx.client) < MAX_WINDOWS_PER_CONNECTION {
            let created = cx.server.create_window(cx.client, cx.pid, rect, cx.fx);
            cx.server.tell_clients(cx.fx);
            created
        } else {
            None
        };
        let wid = created.ok_or(ReturnCode::CG_FAILURE)?;
        // Whether a new window has an alpha channel depends on `CreateWindow`'s flags word. The four recordings hold 80
        // windows: 40 made with 0x94 (has alpha, every one), 8 with 0x20d (no alpha, every one; each app then calls
        // `SetWindowHasAlpha(1)`), and 32 with 0, whose has-alpha nobody asked. No rule over the bits follows from
        // two values, so exactly these two are modelled and any other word keeps the default (no alpha).
        if self.flags == CREATE_FLAGS_WITH_ALPHA {
            cx.server.set_window_opaque((cx.pid, wid), false);
        }
        if self.tags != WindowTags::default() {
            cx.server.set_window_tags((cx.pid, wid), self.tags, false);
        }
        // The window's state page stays read-write: nothing known says the client only reads it (unlike the
        // event and display pages), so it keeps the access the relay always gave.
        let state = cx
            .server
            .new_memory(
                cx.client,
                WINDOW_STATE_PAGE_SIZE,
                MemoryAccess::ReadWrite,
                cx.fx,
            )
            .ok_or(MigError::BadArguments)?;
        if let Some(win) = cx.server.windows.get_mut((cx.pid, wid)) {
            win.state_page = Some(state);
        }
        Ok(CreateWindowReply {
            state,
            wid,
            connection: cx.client,
            unknown: 0x3_0007,
            one: 1,
            color_space: DEFAULT_COLOR_SPACE,
        })
    }
}

impl WindowHandler for GetWindowShapeBounds {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let rect = win.map(Window::rect).unwrap_or_default();
        Ok(ShapeBoundsReply { rect })
    }
}

impl WindowHandler for GetWindowTransform {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn for_menu_bar<B: Backings>(&self, _: &Cx<'_, B>) -> Option<Answer<Self>> {
        // The bar starts at the desktop's origin.
        Some(Ok(window_transform(*self, None)))
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(window_transform(self, cx.server.window(key)))
    }
}

impl WindowHandler for GetWindowLevel {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn for_menu_bar<B: Backings>(&self, _: &Cx<'_, B>) -> Option<Answer<Self>> {
        let level = i32::from(WindowLevel::MainMenu);
        Some(Ok(WordsReply::new([level.cast_unsigned()])))
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let level = win.map_or(0, |win| i32::from(win.own_level()));
        Ok(WordsReply::new([level.cast_unsigned()]))
    }
}

impl WindowHandler for GetWindowTags {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let tags = win.map_or(0, |win| win.tags().low_u64());
        Ok(WordsReply::new([tags as u32, (tags >> 32) as u32]))
    }
}

impl WindowHandler for GetWindowResolution {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let resolution = win.map_or_else(|| PixelScale::new(1.0), Window::resolution);
        Ok(ResolutionReply { resolution })
    }
}

impl WindowHandler for GetWindowHasAlpha {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(cx.server.window(key).is_some_and(Window::has_alpha))
    }
}

/// Provisional: 4 in 12 of 12 recorded replies.
impl WindowHandler for GetWindowDepth {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Provisional;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, _: WindowKey, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(WordsReply::new([4]))
    }
}

/// The window's ordered state, not whether it is drawn: a window fading out is still drawn and not ordered in.
impl WindowHandler for WindowIsOrderedIn {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(cx.server.window(key).is_some_and(Window::is_ordered_in))
    }
}

impl WindowHandler for GetWindowColorProfile {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Stored;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let space = win.map_or(DEFAULT_COLOR_SPACE, |win| win.attributes.color_space);
        Ok(WordsReply::new([space.0]))
    }
}

/// Provisional: the group is empty in 206 of 218 recorded replies (`goal27-mig-paired*`); in the other 12 it holds one
/// window, which is not the one asked about in the 6 of them whose region the recording kept (0x49 gives 0x4b, 0x4a gives
/// 0x4c). Which windows join a group is not known, so the answer is the empty group.
impl WindowHandler for GetWindowMovementGroup {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Provisional;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, _: WindowKey, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(MovementGroupReply {
            windows: Vec::new(),
        })
    }
}

impl WindowHandler for GetWindowOrderingGroup {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(OrderingGroupReply {
            windows: cx.server.ordering_group(key),
        })
    }
}

impl WindowHandler for RemoveWindowFromWindowOrderingGroup {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.remove_from_ordering_group(key);
        Ok(())
    }
}

/// The connection that owns a window.
impl WindowHandler for GetWindowOwner {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn for_menu_bar<B: Backings>(&self, _: &Cx<'_, B>) -> Option<Answer<Self>> {
        // Unlike `FindWindow`, this names the connection the bar really belongs to, WindowServer's own 0, and not the front
        // app's.
        Some(Ok(WordsReply::new(owner_words(ConnectionId::default()))))
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key).ok_or(ReturnCode::CG_FAILURE)?;
        Ok(WordsReply::new(owner_words(win.owner())))
    }
}

impl WindowHandler for GetWindowRightHolder {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn for_menu_bar<B: Backings>(&self, cx: &Cx<'_, B>) -> Option<Answer<Self>> {
        // As in `FindWindow`: the front app's, or none.
        let owner = cx.server.menu_bar_owner().unwrap_or_default();
        Some(right_holder(self.right, Some(owner)))
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        right_holder(self.right, cx.server.window(key).map(Window::owner))
    }
}

/// Provisional: all ones in 2 of 2 replies, which reads as "no managed display".
impl WindowHandler for CopyManagedDisplayForWindow {
    const ACCESS: Access = Access::Read;
    const OUTCOME: Outcome = Outcome::Provisional;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, _: WindowKey, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(WordsReply::new([u32::MAX; 4]))
    }
}

/// Provisional: nothing says what it reorders.
impl Handler for ReorderWindows {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(())
    }
}
