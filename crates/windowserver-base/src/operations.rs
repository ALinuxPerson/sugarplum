//! The operations on the session's state that both protocols share: what a client's request does once it is decoded and
//! checked. The socket protocol's requests ([`crate::requests`]) and Apple's Mach requests both end here.

mod ordering;

use std::time::Duration;

use sugarplum_models::display::backing_size;
use sugarplum_models::{
    BackingType, ConnectionId, DesktopPoint, DesktopRect, DisplayUuid, DockOrientation, DockReason,
    GroupOrdering, MenuBarRecord, OrderPlace, Pid, PixelScale, PixelSize, ScreenshotError,
    ScreenshotFlags, Seq, Stride, TransformPlacement, WindowId, WindowLevel, WindowRole,
    WindowTags,
};
use sugarplum_protocol::{AppPolicy, ClientMessage, DockBounds, FadeProperty, ServerMessage};

use crate::{
    Backings, ChangeKind, Effects, ScreenshotRequest, TransformError, Window, WindowKey,
    WindowListRequest, WindowServer, WindowTransform, screenshot, window_list,
};

/// Where a new window goes on an axis if the app asks for a spot off screen.
const OFF_SCREEN_PLACEMENT: i32 = 120;

/// The bytes of a window title, as the socket path carries them (a frame's text field).
const MAX_TITLE_BYTES: usize = sugarplum_protocol::Frame::TEXT_MAX;

/// A title cut to what the socket path carries ([`MAX_TITLE_BYTES`]), at a character boundary.
fn truncated_title(mut title: String) -> String {
    if title.len() > MAX_TITLE_BYTES {
        let mut end = MAX_TITLE_BYTES;
        while !title.is_char_boundary(end) {
            end -= 1;
        }
        title.truncate(end);
    }
    title
}

impl<B: Backings> WindowServer<B> {
    /// Keep what `client` says about its menu bar. Shared by the socket protocol's `MenuBars` and Apple's `SetMenuBars`.
    /// Returns whether the screen changed.
    pub fn set_menu_bar(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        record: MenuBarRecord,
        fx: &mut Effects,
    ) -> bool {
        // Whoever sends it, the record is kept; only the owner's changes the screen.
        let changed = self.menu_bars.set(client, record);
        if changed {
            self.layout_status(None, fx);
        }
        tracing::debug!(
            pid = pid.0,
            cid = client.0,
            owner = self.menu_bars.owner() == Some(client),
            image = record.image_window.0,
            highlighted = record.highlight.is_some(),
            "menu bar record"
        );
        changed
    }

    /// Set how opaque a window is, from 0 to 1, over `duration` or at once if that is zero. Returns whether the screen changed;
    /// [`Self::fading`] says whether it will. A number that is not one changes nothing.
    pub fn set_window_alpha(&mut self, key: WindowKey, alpha: f32, duration: Duration) -> bool {
        let Some(win) = self.windows.get_mut(key).filter(|_| !alpha.is_nan()) else {
            return false;
        };
        tracing::debug!(
            pid = key.0.0,
            wid = key.1.0,
            alpha,
            ?duration,
            "window alpha"
        );
        win.set_alpha(alpha, duration)
    }

    /// Set one of the transforms a window is drawn with, or remove it with an identity. The window's frame does not change:
    /// events, moves and the window lists go by it as before. Returns whether the screen changed.
    ///
    /// # Errors
    ///
    /// Returns [`TransformError`], and changes nothing, for a transform that has no inverse or one more than a window may have.
    pub fn set_window_transform(
        &mut self,
        key: WindowKey,
        placement: TransformPlacement,
        transform: WindowTransform,
    ) -> Result<bool, TransformError> {
        let Some(win) = self.windows.get_mut(key) else {
            return Ok(false);
        };
        let changed = win.transforms.set(placement, transform)?;
        let drawn = win.transforms.picture(win.rect).is_some();
        tracing::debug!(
            pid = key.0.0,
            wid = key.1.0,
            placement = format_args!("{:#x}", placement.0),
            options = transform.options,
            matrix = ?transform.transform.to_array(),
            drawn,
            "window transform"
        );
        Ok(changed)
    }

    /// Give a window a role on a display, in place of the window that had it, or give it to none with [`WindowId::NONE`]. It has
    /// the role until it is released. Returns whether it was given: nothing changes for a display, role or window that does not
    /// exist. As on Big Sur, any client may name any window.
    pub fn set_role_window(
        &mut self,
        display: DisplayUuid,
        role: WindowRole,
        wid: WindowId,
    ) -> bool {
        let window = (wid != WindowId::NONE).then_some(wid);
        self.spaces.is_display(display)
            && window.is_none_or(|wid| self.find_window(wid).is_some())
            && self.spaces.set_role_window(role, window)
    }

    /// What the window `wid` can snap to while it is resized, front to back: the windows on screen from level 0 up to its own
    /// that are opaque enough and not behind one of the others, then the Dock. `None` if there is no such window.
    ///
    /// Big Sur leaves out more: a window whose app says so in a property (`SLWindowDisallowSnappingTargetKey`), and one of the
    /// same movement group, which this server does not have. It also reports only the visible part of a window that is partly
    /// covered, and only the edges of it that can be seen; here that is the whole frame.
    pub fn snapping_rects(&self, wid: WindowId) -> Option<Vec<DesktopRect>> {
        /// How opaque a window must be to snap to, as on Big Sur.
        const MIN_ALPHA: f32 = 0.2;
        /// The Dock's rectangle counts if both of its sides are longer than this, as on Big Sur.
        const MIN_DOCK_SIDE: u32 = 4;

        let level = self.find_window(wid)?.level;
        let mut rects: Vec<DesktopRect> = Vec::new();
        for win in self.visible_windows().rev() {
            let rect = win.rect();
            if win.wid() != wid
                && (WindowLevel::Normal..=level).contains(&win.level)
                && win.alpha() >= MIN_ALPHA
                && !rect.size.is_empty()
                && !rects
                    .iter()
                    .any(|front| front.to_f64().contains_rect(&rect.to_f64()))
            {
                rects.push(rect);
            }
        }
        let dock = self.dock_bounds().rect;
        if dock.size.width.min(dock.size.height) > MIN_DOCK_SIDE {
            rects.push(dock);
        }
        Some(rects)
    }

    /// Create a window for `client`: allocate its id, place and record it as `ClientMessage::Create` says, and make
    /// the client its owner. Shared by the socket protocol's `Create` and Apple's `CreateWindow`. Returns the new
    /// window and whether the screen changed, or `None` if the client has the most windows it may.
    pub(crate) fn create_window(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        rect: DesktopRect,
        backing_type: BackingType,
        fx: &mut Effects,
    ) -> Option<(WindowId, bool)> {
        let wid = self.windows.allocate(client)?;
        let changed = self.apply(
            pid,
            Seq::default(),
            ClientMessage::Create {
                wid,
                rect,
                backing_type,
            },
            fx,
        );
        self.windows
            .get_mut((pid, wid))
            .expect("created window")
            .owner = client;
        Some((wid, changed))
    }

    /// Create a window for `client`, its owner, where [`ClientMessage::Create`] would place it, but not ordered in until the
    /// client orders it: a frame that arrives first is stored, not mapped. Returns the new window and whether the screen
    /// changed, or `None` if the client has the most windows it may.
    pub fn create_window_ordered_out(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        rect: DesktopRect,
        backing_type: BackingType,
        fx: &mut Effects,
    ) -> Option<(WindowId, bool)> {
        let (wid, changed) = self.create_window(client, pid, rect, backing_type, fx)?;
        if let Some(win) = self.windows.get_mut((pid, wid)) {
            win.ordered = Some(false);
        }
        Some((wid, changed))
    }

    /// Keep whole rows of a window's `size` pixels, from row `first_row` ([`Backings::store`]), and take what is kept as
    /// its next frame. Returns whether the screen changed: not if there is no such window.
    pub fn store_frame(
        &mut self,
        key: WindowKey,
        size: PixelSize,
        first_row: u32,
        rows: &[u8],
    ) -> bool {
        let Some(win) = self.windows.get_mut(key) else {
            return false;
        };
        win.take_frame(size, Stride::packed(size.width));
        self.backings.store(key, size, first_row, rows);
        true
    }

    /// Change the state as an accepted message of process `pid` says. Returns whether the screen
    /// changed.
    ///
    /// This is where the requests of every protocol end. The caller has checked that the sender may make this one: `apply`
    /// itself does not look at who owns the window. `seq` numbers the answer of the requests that are answered later (a
    /// screenshot, a window list); no other request is answered here. Messages to clients and the
    /// [changes](Effects::changes) a layer may follow are added to `fx`.
    pub fn apply(
        &mut self,
        pid: Pid,
        seq: Seq,
        mut message: ClientMessage,
        fx: &mut Effects,
    ) -> bool {
        use ClientMessage as C;
        if self.sessions.needs_layout(pid) {
            let name = self.config.keyboard_layout.clone();
            tracing::info!(pid = pid.0, layout = %name, "sending keyboard layout");
            self.notify(pid, ServerMessage::KeyboardLayout { name }, fx);
        }
        let wid = message.wid();
        let key = (pid, wid);
        let places = matches!(
            message,
            C::Create { .. }
                | C::Shape { .. }
                | C::Move { .. }
                | C::Order { .. }
                | C::Title { .. }
                | C::Flush { .. }
        );
        if places && !self.windows.contains(key) {
            self.stacking.push(key, &self.windows);
        }
        let status = self.stacking.status.contains(&key);
        // Status slots and shapes in window coordinates keep the current origin.
        if let Some(win) = self.windows.get(key) {
            match &mut message {
                C::Create { rect, .. } if status => rect.origin = win.rect.origin,
                C::Shape {
                    rect, keep_origin, ..
                } if status || *keep_origin => rect.origin = win.rect.origin,
                C::Move { origin, .. } if status => *origin = win.rect.origin,
                _ => {}
            }
        }
        let resized = status
            && match message {
                C::Create { rect, .. } | C::Shape { rect, .. } => self
                    .windows
                    .get(key)
                    .is_some_and(|win| win.rect.size != rect.size),
                _ => false,
            };
        let size_before = self.windows.get(key).map(Window::pixel_size);
        let changed = match message {
            C::StatusItem { registered, .. } => {
                self.register_status_item(key, registered, status, fx)
            }
            C::AppPolicy(policy) => self.set_app_policy(pid, policy),
            C::Create {
                rect, backing_type, ..
            } => self.place_new_window(key, rect, backing_type),
            C::Shape { rect, .. } => self.shape_window(key, rect),
            C::Move { origin, .. } => self.move_window(key, origin),
            C::Order {
                place, relative_to, ..
            } => {
                self.order_window(key, place, relative_to, fx);
                true
            }
            C::Title { title, .. } => self.title_window(key, title),
            C::Flush {
                size,
                stride,
                generation,
                frame,
                ..
            } => {
                let taken = self.flush_window(key, size, stride, generation, frame);
                // A refused frame changed nothing, so nothing follows it either.
                if !taken {
                    return false;
                }
                taken
            }
            C::Release { .. } => self.release_window(key, status, fx),
            C::Level { level, .. } => self.set_level(key, level, status),
            C::WindowFade { property, .. } => self.set_fade(key, property),
            C::WindowOpacity { opaque, .. } => {
                if let Some(win) = self.windows.get_mut(key) {
                    win.opaque = opaque;
                }
                false
            }
            C::WindowResolution { resolution, .. } => self.set_resolution(key, resolution),
            C::WindowTags { mask, clear, .. } => self.set_tags(key, mask, clear),
            C::AddToOrderingGroup {
                parent, ordering, ..
            } => self.add_to_ordering_group(key, parent, ordering),
            C::RemoveFromOrderingGroup { .. } => {
                self.groups.detach_from_parent(key);
                tracing::debug!(pid = pid.0, wid = wid.0, "ordering group remove");
                false
            }
            C::DeferredOrdering { .. } => self.deferred_ordering(key, fx),
            C::ActivatePid { target, options } => self.request_activation(pid, target, options, fx),
            C::Screenshot { name, flags } => self.request_screenshot(pid, seq, name, flags, fx),
            C::WindowList { name } => self.request_window_list(pid, seq, name, fx),
            C::Connect
            | C::WindowBounds { .. }
            | C::WindowAt { .. }
            | C::WindowMetadata { .. }
            | C::Spaces { .. }
            | C::PointerState
            | C::BackgroundEvents { .. }
            | C::BackgroundMask { .. }
            | C::MenuBars(_)
            | C::Transaction { .. }
            | C::CopyOrderingGroup { .. }
            | C::MachRequest { .. }
            | C::MachMemoryData { .. }
            | C::MachFrontAppReported { .. }
            | C::Present
            | C::DockBounds => {
                tracing::debug!("unhandled request pid={pid}");
                false
            }
        };
        if resized {
            self.layout_status(Some(key), fx);
        }
        if let Some(before) = size_before
            && let Some(size) = self.windows.get(key).map(Window::pixel_size)
            && size != before
        {
            fx.report(ChangeKind::WindowResized { key, size });
        }
        changed
    }

    // What `apply` does for each message with more to it than a line. Each returns whether the screen changed. `status` is
    // whether the window was a status item when the message came.

    /// Register or unregister the window as a status item, and order it in or out.
    fn register_status_item(
        &mut self,
        key: WindowKey,
        register: bool,
        status: bool,
        fx: &mut Effects,
    ) -> bool {
        if register && !status && self.windows.contains(key) {
            self.stacking.status.push(key);
        } else if !register {
            self.stacking.status.retain(|&k| k != key);
            if let Some(win) = self.windows.get_mut(key) {
                win.status_hidden = false;
            }
        }
        if register {
            self.change_level(key, WindowLevel::Status);
        }
        self.layout_status(register.then_some(key), fx);
        let place = if register {
            OrderPlace::Above
        } else {
            OrderPlace::Out
        };
        self.order_window(key, place, WindowId::NONE, fx);
        true
    }

    /// Keep whether an app is a UI element, which never owns the menu bar.
    fn set_app_policy(&mut self, pid: Pid, policy: AppPolicy) -> bool {
        let ui_element = policy == AppPolicy::UiElement;
        tracing::info!(pid = pid.0, ui_element, "app policy");
        self.sessions.set_ui_element(pid, ui_element);
        false
    }

    /// Record a new window where the app asked for it, or at [`OFF_SCREEN_PLACEMENT`].
    fn place_new_window(
        &mut self,
        key: WindowKey,
        rect: DesktopRect,
        backing_type: BackingType,
    ) -> bool {
        let (pid, wid) = key;
        let desktop = self.config.desktop;
        let place = |pos: i32, extent: u32| {
            if (0..i64::from(extent)).contains(&i64::from(pos)) {
                pos
            } else {
                OFF_SCREEN_PLACEMENT
            }
        };
        let win = self.windows.entry(key);
        win.rect = DesktopRect {
            origin: DesktopPoint::new(
                place(rect.origin.x, desktop.width),
                place(rect.origin.y, desktop.height),
            ),
            size: rect.size,
        };
        win.backing_type = if backing_type == BackingType::Retained {
            BackingType::Buffered
        } else {
            backing_type
        };
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            pos = %format_args!("({},{})", win.rect.origin.x, win.rect.origin.y),
            size = %format_args!("{}x{}", rect.size.width, rect.size.height),
            "window created"
        );
        true
    }

    /// Give a window a new frame. A new size drops its pixels.
    fn shape_window(&mut self, key: WindowKey, rect: DesktopRect) -> bool {
        let (pid, wid) = key;
        let win = self.windows.entry(key);
        if win.rect.size != rect.size {
            win.backing_size = PixelSize::default();
            self.backings.unmap(key);
        }
        win.rect = rect;
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            pos = %format_args!("({},{})", rect.origin.x, rect.origin.y),
            size = %format_args!("{}x{}", rect.size.width, rect.size.height),
            "window shaped"
        );
        true
    }

    /// Move a window.
    fn move_window(&mut self, key: WindowKey, origin: DesktopPoint) -> bool {
        let (pid, wid) = key;
        self.windows.entry(key).rect.origin = origin;
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            pos = %format_args!("({},{})", origin.x, origin.y),
            "window moved"
        );
        true
    }

    /// Title a window.
    fn title_window(&mut self, key: WindowKey, title: String) -> bool {
        let (pid, wid) = key;
        let win = self.windows.entry(key);
        win.title = truncated_title(title);
        tracing::info!(pid = pid.0, wid = wid.0, title = ?win.title, "window titled");
        // Mark the extra before its first frame and before AppKit's
        // later status-slot registration can identify it.
        if win.title.starts_with("com.apple.menuextra.") {
            self.change_level(key, WindowLevel::Status);
        }
        true
    }

    /// Take a frame an app drew into its buffer file. `false` if it does not fit the window as it is now: nothing changed.
    fn flush_window(
        &mut self,
        key: WindowKey,
        size: PixelSize,
        stride: Stride,
        generation: u32,
        frame: u32,
    ) -> bool {
        let (pid, wid) = key;
        let display = self.display();
        let Some(win) = self.windows.get_mut(key) else {
            return false;
        };
        // Geometry comes from create, move and shape requests. A
        // frame produced before a resize or resolution switch cannot
        // replace the backing with the wrong dimensions.
        if win.rect.size.is_empty() || size.is_empty() {
            return false;
        }
        let window_scale = display.window_scale(win.resolution);
        let expected = backing_size(win.rect.size, window_scale);
        if size != expected {
            return false;
        }
        let min_stride = Stride::packed(size.width);
        let max_stride = sugarplum_models::display::max_stride(size.width);
        let effective_stride = if stride.0 > 0 { stride } else { min_stride };
        if effective_stride > max_stride {
            return false;
        }
        if effective_stride < min_stride {
            return false;
        }
        if win.backing_size != size || win.generation != generation {
            self.backings.unmap(key);
        }
        win.generation = generation;
        win.take_frame(size, effective_stride);
        self.backings.map(key);
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            pos = %format_args!("({},{})", win.rect.origin.x, win.rect.origin.y),
            size = %format_args!("{}x{}", win.rect.size.width, win.rect.size.height),
            backing = %format_args!("{}x{}", size.width, size.height),
            stride = %win.stride,
            seq = frame,
            "window flushed"
        );
        true
    }

    /// Remove a window and everything kept about it.
    fn release_window(&mut self, key: WindowKey, status: bool, fx: &mut Effects) -> bool {
        let (pid, wid) = key;
        let front = self.is_active_front(key);
        if let Some(win) = self.windows.remove(key) {
            fx.report(ChangeKind::WindowReleased {
                key,
                owner: win.owner,
            });
            self.spaces.forget_window(wid);
            self.drop_buffer(key, self.sessions.buffers_of(win.owner));
        }
        if status {
            self.stacking.status.retain(|&k| k != key);
            self.layout_status(None, fx);
        }
        self.stacking.remove(key);
        self.groups.detach_all(key);
        self.forget_input_focus(key);
        tracing::info!(pid = pid.0, wid = wid.0, "window released");
        self.pass_focus_on(front, fx);
        true
    }

    /// Set a window's level, which a status item keeps.
    fn set_level(&mut self, key: WindowKey, level: WindowLevel, status: bool) -> bool {
        let (pid, wid) = key;
        if !self.windows.contains(key) {
            return false;
        }
        let level = if status { WindowLevel::Status } else { level };
        self.change_level(key, level);
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            level = i32::from(level),
            "window level set"
        );
        true
    }

    /// Give a window a level. Every change of a level ends here, because the stack is sorted by level.
    /// As on Big Sur, the level it already has moves nothing, and a new one takes the window to its top.
    /// If windows of its ordering group that are ordered in and at the new level belong above it, all of
    /// the group's windows there go to the top together, in group order. Those at other levels stay where
    /// they are, and so do activation and the keyboard.
    fn change_level(&mut self, key: WindowKey, level: WindowLevel) {
        let Some(win) = self.windows.get_mut(key).filter(|win| win.level != level) else {
            return;
        };
        win.level = level;
        let mapped = win.mapped;
        self.stacking.level_changed(key, &self.windows);
        if !mapped {
            return;
        }
        let mut group = self.groups.bottom_to_top(key);
        group.retain(|&member| {
            self.windows
                .get(member)
                .is_some_and(|win| win.mapped && win.level == level)
        });
        if group.last() != Some(&key) {
            for member in group {
                self.stacking.raise_in_level(member, &self.windows);
            }
        }
    }

    /// Set how a window goes when it is ordered out.
    fn set_fade(&mut self, key: WindowKey, property: FadeProperty) -> bool {
        if let Some(win) = self.windows.get_mut(key) {
            match property {
                FadeProperty::OnOrderOut(on) => win.fade_on_order_out = on,
                FadeProperty::Duration(duration) => win.fade_duration = duration,
            }
        }
        false
    }

    /// Set a window's resolution, which drops pixels of another size.
    fn set_resolution(&mut self, key: WindowKey, resolution: PixelScale) -> bool {
        let display = self.display();
        if resolution.get().is_finite()
            && resolution.get() > 0.0
            && let Some(win) = self.windows.get_mut(key)
            && (win.resolution.get() - resolution.get()).abs() > f64::EPSILON
        {
            win.resolution = resolution;
            // A late resolution notification can describe the already
            // presented Dock. Its observer skips identical frames.
            if win.backing_size != backing_size(win.rect.size, display.window_scale(resolution)) {
                win.backing_size = PixelSize::default();
                self.backings.unmap(key);
            }
        }
        false
    }

    /// Set or clear bits of a window's tags.
    fn set_tags(&mut self, key: WindowKey, mask: WindowTags, clear: bool) -> bool {
        let (pid, wid) = key;
        if let Some(win) = self.windows.get_mut(key) {
            if clear {
                win.tags.remove(mask);
            } else {
                win.tags.insert(mask);
            }
            // Shows which bits AppKit sets: only the prevents-activation one is acted on.
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                clear,
                tags = %format_args!("{:#034x}", win.tags.as_u128()),
                "window tags"
            );
        }
        false
    }

    /// Attach a window to a parent of the same connection.
    fn add_to_ordering_group(
        &mut self,
        key: WindowKey,
        parent: WindowId,
        ordering: GroupOrdering,
    ) -> bool {
        let (pid, wid) = key;
        let parent_key = (pid, parent);
        let same_owner = self.windows.get(parent_key).map(|win| win.owner)
            == self.windows.get(key).map(|win| win.owner);
        let attached = same_owner && self.groups.attach(parent_key, key, ordering);
        tracing::debug!(
            pid = pid.0,
            parent = parent.0,
            child = wid.0,
            ordering = i32::from(ordering),
            attached,
            "ordering group add"
        );
        false
    }

    /// Carry out the click activation that waits for the window's owner, if there is one.
    fn deferred_ordering(&mut self, key: WindowKey, fx: &mut Effects) -> bool {
        let (pid, wid) = key;
        if self.sessions.pending_click == Some(key) {
            self.sessions.pending_click = None;
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                "deferred ordering completes the click"
            );
            self.complete_click(key, fx)
        } else {
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                "deferred ordering without a pending click"
            );
            false
        }
    }

    /// Ask the caller for a screenshot.
    fn request_screenshot(
        &self,
        pid: Pid,
        seq: Seq,
        name: String,
        flags: ScreenshotFlags,
        fx: &mut Effects,
    ) -> bool {
        if screenshot::valid_name(&name) {
            fx.screenshots.push(ScreenshotRequest {
                pid,
                seq,
                name,
                flags,
            });
        } else {
            tracing::warn!("screenshot failed name={name:?} error=invalid name");
            self.reply_screenshot(pid, seq, Err(ScreenshotError::Name), (0, 0), fx);
        }
        false
    }

    /// Ask the caller to write the window list.
    fn request_window_list(&self, pid: Pid, seq: Seq, name: String, fx: &mut Effects) -> bool {
        if window_list::valid_name(&name) {
            let (list, count) = self.window_list();
            fx.window_lists.push(WindowListRequest {
                pid,
                seq,
                name,
                json: list.to_string(),
                count,
            });
        } else {
            tracing::warn!("window list failed name={name:?} error=invalid name");
            let reply = ServerMessage::WindowList {
                seq,
                result: Err(ScreenshotError::Name),
                count: 0,
            };
            self.notify(pid, reply, fx);
        }
        false
    }

    /// Place the status items right to left from the top right corner, and tell the apps whose item
    /// moved or came back. `notify` is told even if its item did not move.
    ///
    /// The items get the rightmost `min(available space, bar width)` points, where the available
    /// space is the one in the record on screen (the whole bar without one). Every item from the
    /// first that does not fit is hidden: neither drawn nor hit, and sent no frame. Items that stay
    /// visible do not move. The owner of a hidden item is not told that it was hidden, as real macOS
    /// does; its window only stops being on screen.
    pub(crate) fn layout_status(&mut self, notify: Option<WindowKey>, fx: &mut Effects) {
        let width = self.config.desktop.width;
        let room = self
            .menu_bars
            .shown()
            .and_then(|(_, record)| record.available_space)
            .map_or(width, |space| {
                u32::try_from(space.get()).unwrap_or(0).min(width)
            });
        let mut used = 0u32;
        let mut fits = true;
        for index in 0..self.stacking.status.len() {
            let key @ (pid, wid) = self.stacking.status[index];
            let Some(win) = self.windows.get_mut(key) else {
                continue;
            };
            fits = fits && used.saturating_add(win.rect.size.width) <= room;
            if !fits {
                win.status_hidden = true;
                continue;
            }
            used += win.rect.size.width;
            let was_hidden = std::mem::take(&mut win.status_hidden);
            let slot = DesktopPoint::new(width.saturating_sub(used) as i32, 0);
            if win.rect.origin == slot && notify != Some(key) && !was_hidden {
                continue;
            }
            win.rect.origin = slot;
            let frame = win.geometry();
            tracing::info!(
                pid = pid.0,
                wid = wid.0,
                x = frame.rect.origin.x,
                width = frame.rect.size.width,
                "status frame"
            );
            self.notify(pid, ServerMessage::StatusFrame(frame), fx);
        }
    }

    /// Where the Dock is: its visible pixels.
    pub fn dock_bounds(&self) -> DockBounds {
        let desktop = self.config.desktop;
        // The Dock's window can cover the desktop. Only its visible pixels
        // occupy screen space, just as only those pixels receive clicks.
        let bounds = self
            .visible_windows()
            .filter(|win| win.is_dock())
            .filter_map(|win: &Window| win.pixel_bounds(self.backings.pixels(win.key())?, desktop))
            .reduce(|visible, other| visible.union(&other));
        let rect = if let Some(visible) = bounds {
            DesktopRect::new(
                visible.min.x as i32,
                visible.min.y as i32,
                visible.width() as u32,
                visible.height() as u32,
            )
        } else {
            DesktopRect::new(0, desktop.height as i32, desktop.width, 0)
        };
        // Big Sur's bottom Dock orientation, with no special reason.
        DockBounds {
            rect,
            orientation: DockOrientation::Bottom,
            reason: DockReason::NONE,
        }
    }
}
