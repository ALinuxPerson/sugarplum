//! Apple's window routines.
//!
//! A routine about one window implements [`WindowHandler`], which checks that the window is there and that the sender may do
//! what it asks. The handler calls the method of [`WindowServer`](crate::WindowServer) that does it, or reads the window's
//! state. What nothing acts on is stored in the window's [`WindowAttributes`](crate::WindowAttributes), so a getter returns
//! what was set.

mod handler;
mod helpers;
mod ordering;

use std::time::Duration;

use sugarplum_models::{
    ConnectionId, Desktop, DesktopPoint, DesktopRect, MemoryAccess, OrderPlace, PixelScale,
    ReturnCode, WindowId, WindowLevel, WindowTags,
};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::replies::WordsReply;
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

use crate::limits::{
    MAX_BLOB_BYTES, MAX_NAMED_REGIONS_PER_WINDOW, MAX_PROPERTIES_PER_CONNECTION,
    MAX_PROPERTIES_PER_WINDOW, MAX_PROPERTY_BYTES, MAX_WINDOWS_PER_CONNECTION,
};
use crate::skylight::handler::{Answer, Cx, Handler, Outcome, run};
use crate::skylight::window::handler::{Access, WindowHandler};
use crate::skylight::window::helpers::{
    CREATE_FLAGS_WITH_ALPHA, fade_duration, over_shape_limit, owner_words, right_holder,
    window_transform,
};
use crate::window::DEFAULT_COLOR_SPACE;
use crate::{Backings, Window, WindowKey, WindowTransform};

pub(super) fn window_call<B: Backings>(call: WindowCall, cx: &mut Cx<'_, B>) -> Option<Vec<u8>> {
    use WindowCall as W;
    match call {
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
        W::Shape(request) => run(request, cx),
        W::OpaqueShape(request) => run(request, cx),
        W::EventShape(request) => run(request, cx),
        W::ShapeBounds(request) => run(request, cx),
        W::GetTransform(request) => run(request, cx),
        W::SetTransform(request) => run(request, cx),
        W::SetAlpha(request) => run(request, cx),
        W::SetLevel(request) => run(request, cx),
        W::GetLevel(request) => run(request, cx),
        W::GetTags(request) => run(request, cx),
        W::SetResolution(request) => run(request, cx),
        W::GetResolution(request) => run(request, cx),
        W::SetHasAlpha(request) => run(request, cx),
        W::GetHasAlpha(request) => run(request, cx),
        W::GetDepth(request) => run(request, cx),
        W::IsOrderedIn(request) => run(request, cx),
        W::GetColorProfile(request) => run(request, cx),
        W::EnableOcclusion(request) => run(request, cx),
        W::MovementGroup(request) => run(request, cx),
        W::OrderingGroup(request) => run(request, cx),
        W::AddToOrderingGroup(request) => run(request, cx),
        W::RemoveFromOrderingGroup(request) => run(request, cx),
        W::SetProperty(request) => run(request, cx),
        W::Owner(request) => run(request, cx),
        W::RightHolder(request) => run(request, cx),
        W::ManagedDisplay(request) => run(request, cx),
        W::MoveOnSeed(request) => run(request, cx),
        W::ShadowProperties(request) => run(request, cx),
        W::CornerMask(request) => run(request, cx),
        W::SetRegion(request) => run(request, cx),
        W::DeleteRegion(request) => run(request, cx),
        W::OrderFront(request) => run(request, cx),
        W::DeferredOrdering(request) => run(request, cx),
        W::MenuBars(request) => run(request, cx),
        W::Reorder(request) => run(request, cx),
        W::DeleteProperty(request) => run(request, cx),
        W::SetEventMask(request) => run(request, cx),
        W::SetOneShot(request) => run(request, cx),
        W::SetColorProfile(request) => run(request, cx),
        W::ShadowParameters(request) => run(request, cx),
        W::ActiveShadow(request) => run(request, cx),
        W::KeyAppearance(request) => run(request, cx),
        W::MainAppearance(request) => run(request, cx),
        W::TrustedForObscuring(request) => run(request, cx),
        W::Constraints(request) => run(request, cx),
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

/// The region is in window coordinates (every recorded Calculator region starts at 0 0): a shape sets the size and keeps the
/// origin, which `MoveWindowOnMatchingDisplayChangedSeed` sets.
impl WindowHandler for ShapeWindow {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn over_limit<B: Backings>(&self, _: WindowKey, _: &Cx<'_, B>) -> Option<&'static str> {
        over_shape_limit(&self.shape)
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        // The frame the shape would have at the window's current origin: window-local points to desktop points.
        let origin = cx
            .server
            .window(key)
            .map_or_else(DesktopPoint::default, |win| win.rect().origin);
        // A corner that does not fit in desktop points is refused as bad arguments, changing nothing.
        let rect = match self.shape.bounds() {
            None => DesktopRect::default(),
            Some(bounds) => {
                DesktopRect::from_window_box(bounds, origin).ok_or(MigError::BadArguments)?
            }
        };
        cx.server.resize_window(key, rect.size, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

impl WindowHandler for SetWindowOpaqueShape {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Stored;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn over_limit<B: Backings>(&self, _: WindowKey, _: &Cx<'_, B>) -> Option<&'static str> {
        over_shape_limit(&self.shape)
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server
            .set_on_window(key, |attributes| attributes.opaque_shape = self.shape);
        Ok(())
    }
}

impl WindowHandler for SetWindowEventShape {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Stored;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn over_limit<B: Backings>(&self, _: WindowKey, _: &Cx<'_, B>) -> Option<&'static str> {
        over_shape_limit(&self.shape)
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server
            .set_on_window(key, |attributes| attributes.event_shape = self.shape);
        Ok(())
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

impl WindowHandler for SetWindowTransform {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let transform = WindowTransform {
            options: self.options,
            transform: self.transform,
        };
        let set = cx
            .server
            .set_window_transform(key, self.placement, transform);
        match set {
            Ok(changed) => cx.fx.redraw |= changed,
            // Big Sur logs it too, and answers nothing.
            Err(error) => peer_warn!(
                cx.server,
                cx.client,
                "window transform",
                cid = cx.client.0,
                pid = cx.pid.0,
                wid = self.wid.0,
                matrix = ?self.transform.to_array(),
                %error,
                "window transform refused"
            ),
        }
        Ok(())
    }
}

impl WindowHandler for SetWindowListAlpha {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        match self.duration.time() {
            Some(duration) if !self.alpha.is_nan() => {
                cx.fx.redraw |= cx.server.set_window_alpha(key, self.alpha, duration);
            }
            _ => peer_warn!(
                cx.server,
                cx.client,
                "window alpha",
                cid = cx.client.0,
                pid = cx.pid.0,
                wid = self.wid.0,
                alpha = self.alpha,
                duration_secs = self.duration.as_sent(),
                "window alpha refused: the opacity or the duration is no usable number"
            ),
        }
        Ok(())
    }
}

impl WindowHandler for SetWindowLevel {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_window_level(key, self.level, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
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

impl WindowHandler for SetWindowResolution {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_window_resolution(key, self.resolution, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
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

impl WindowHandler for SetWindowHasAlpha {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_window_opaque(key, !self.has_alpha);
        Ok(())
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

impl WindowHandler for PackagesEnableWindowOcclusionNotifications {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Stored;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_on_window(key, |attributes| {
            attributes.occlusion_notifications = self.enable;
        });
        // False in 8 of 8: nothing says the window is occluded, and nothing is notified yet.
        Ok(false)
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

/// Keep the property, and act on the title and the fade ones.
impl WindowHandler for SetWindowProperty {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Stored;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn over_limit<B: Backings>(&self, key: WindowKey, cx: &Cx<'_, B>) -> Option<&'static str> {
        let set = cx.server.window(key).map(|win| &win.attributes);
        let size = match &self.value {
            PropertyValue::Other(plist) => plist.len(),
            PropertyValue::String(text) => text.len(),
            PropertyValue::Bool(_) | PropertyValue::Real(_) => 8,
        };
        let held = set.map_or(0, |set| set.properties.len());
        let new = set.is_none_or(|set| !set.properties.contains_key(&self.key));
        let on_connection: usize = cx
            .server
            .windows
            .iter()
            .filter(|win| win.owner() == cx.client)
            .map(|win| win.attributes.properties.len())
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

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(wid = self.wid.0, key = %self.key, "SetWindowProperty");
        match (self.key.as_str(), &self.value) {
            ("kCGSWindowTitle", PropertyValue::String(title)) => {
                cx.server.change_title(key, title.clone(), cx.fx);
            }
            // HIToolbox sets the two to 0.236 and true before it orders a menu out, and the second back to false after.
            ("FadeOnOrderOut", value) => {
                let fades = matches!(value, PropertyValue::Bool(true));
                cx.server.set_fade_on_order_out(key, fades);
            }
            ("FadeDuration", PropertyValue::Real(seconds)) => {
                cx.server.set_fade_duration(key, fade_duration(*seconds));
            }
            _ => {}
        }
        cx.server.set_on_window(key, |attributes| {
            attributes.properties.insert(self.key, self.value);
        });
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

impl WindowHandler for MoveWindowOnMatchingDisplayChangedSeed {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        // A seed that is not the current one is of a display configuration that the client has not caught up with.
        let config = cx.server.display();
        let seeds = cx.server.display_description.seeds(config);
        if self.seed == seeds.changed {
            cx.server.move_window(key, self.point, cx.fx);
            cx.server.tell_clients(cx.fx);
        }
        Ok(())
    }
}

impl WindowHandler for WindowSetShadowProperties {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Stored;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn over_limit<B: Backings>(&self, _: WindowKey, _: &Cx<'_, B>) -> Option<&'static str> {
        (self.plist.len() > MAX_BLOB_BYTES).then_some("shadow properties bytes")
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server
            .set_on_window(key, |attributes| attributes.shadow_properties = self.plist);
        Ok(())
    }
}

impl WindowHandler for SetWindowCornerMask {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Stored;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn over_limit<B: Backings>(&self, _: WindowKey, _: &Cx<'_, B>) -> Option<&'static str> {
        let bytes = self.parameters.len().saturating_add(self.mask.len());
        (bytes > MAX_BLOB_BYTES).then_some("corner mask bytes")
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_on_window(key, |attributes| {
            attributes.corner_mask = Some((self.parameters, self.mask));
        });
        Ok(())
    }
}

impl WindowHandler for SetWindowRegionInline {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn over_limit<B: Backings>(&self, key: WindowKey, cx: &Cx<'_, B>) -> Option<&'static str> {
        let set = cx.server.window(key).map(|win| &win.attributes);
        let new = set.is_none_or(|set| !set.regions.contains_key(&self.name));
        let held = set.map_or(0, |set| set.regions.len());
        if self.region.encode().len() > MAX_BLOB_BYTES {
            Some("region bytes")
        } else if new && held >= MAX_NAMED_REGIONS_PER_WINDOW {
            Some("named regions per window")
        } else {
            None
        }
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_on_window(key, |attributes| {
            attributes.regions.insert(self.name, self.region);
        });
        Ok(())
    }
}

impl WindowHandler for DeleteWindowRegion {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_on_window(key, |attributes| {
            attributes.regions.remove(&self.name);
        });
        Ok(())
    }
}

/// The window is ordered in front whatever the event time, which is 0 at launch (docs/internals/events-and-menus.md); whether
/// WindowServer skips a stale one is not established.
impl WindowHandler for OrderFrontConditionally {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server
            .order_window(key, OrderPlace::Above, WindowId::NONE, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

/// Apple's server brings the window to the front if `force` is set or the event number is newer than the last one it handled,
/// then activates the process if `activate` is set (docs/internals/windowserver-mig.md, "Smaller routines"). Ours completes
/// the pending click only and does not act on the two flags.
impl WindowHandler for DoDeferredOrdering {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Answered;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(
            pid = cx.pid.0,
            wid = self.wid.0,
            psn = %self.psn,
            force = self.force,
            activate = self.activate,
            event_time_ns = self.event_time.as_nanos(),
            event_number = self.event_number,
            activation_number = self.activation_number,
            "deferred ordering"
        );
        cx.server.complete_pending_click(key, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

/// Provisional: nothing says what it reorders.
impl Handler for ReorderWindows {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(())
    }
}

/// Deleting a property the server acts on puts that state back to its default through the setter's own function.
impl WindowHandler for DeleteWindowProperty {
    const ACCESS: Access = Access::Change;
    const OUTCOME: Outcome = Outcome::Stored;

    fn window(&self) -> WindowId {
        self.wid
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(wid = self.wid.0, key = %self.key, "DeleteWindowProperty");
        match self.key.as_str() {
            "kCGSWindowTitle" => cx.server.change_title(key, String::new(), cx.fx),
            "FadeOnOrderOut" => cx.server.set_fade_on_order_out(key, false),
            "FadeDuration" => cx.server.set_fade_duration(key, Duration::ZERO),
            _ => {}
        }
        cx.server.set_on_window(key, |attributes| {
            attributes.properties.remove(&self.key);
        });
        Ok(())
    }
}

/// Implements [`WindowHandler`] for the routines that only store what was sent, with no limit on it.
macro_rules! stored {
    ($($request:ty => |$held:ident, $sent:ident| $store:expr;)*) => {
        $(impl WindowHandler for $request {
            const ACCESS: Access = Access::Change;
            const OUTCOME: Outcome = Outcome::Stored;

            fn window(&self) -> WindowId {
                self.wid
            }

            fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
                let $sent = self;
                cx.server.set_on_window(key, |$held| $store);
                Ok(())
            }
        })*
    };
}

stored! {
    SetWindowEventMask => |held, sent| held.event_mask = sent.mask;
    SetWindowIsOneShot => |held, sent| held.one_shot = sent.one_shot;
    SetWindowColorProfile => |held, sent| held.color_space = sent.color_space;
    SetWindowShadowParametersWithStretch => |held, sent| held.shadow_parameters =
        [sent.w0, sent.w1, sent.w2, sent.w3, sent.w4, sent.w5, sent.w6];
    WindowSetActiveShadowLegacy => |held, sent| held.active_shadow = sent.active;
    SetWindowHasKeyAppearance => |held, sent| held.key_appearance = sent.key;
    SetWindowHasMainAppearance => |held, sent| held.main_appearance = sent.main;
    WindowSetTrustedForObscuring => |held, sent| held.trusted_for_obscuring = sent.trusted;
    PackagesSetWindowConstraints => |held, sent| held.constraints = [
        sent.w0, sent.w1, sent.w2, sent.w3, sent.w4, sent.w5,
        sent.w6, sent.w7, sent.w8, sent.w9, sent.w10, sent.w11,
    ];
}
