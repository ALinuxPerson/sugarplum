//! The operations on the session's state that both protocols share: what a client's request does once it is decoded and
//! checked. The socket protocol's requests ([`crate::requests`]) and Apple's Mach requests both end here.

mod ordering;

use sugarplum_models::display::backing_size;
use sugarplum_models::{
    BackingType, ConnectionId, DesktopPoint, DesktopRect, DockOrientation, DockReason,
    MenuBarRecord, OrderPlace, Pid, PixelSize, ScreenshotError, Seq, Stride, WindowId, WindowLevel,
};
use sugarplum_protocol::{AppPolicy, ClientMessage, DockBounds, FadeProperty, ServerMessage};

use crate::{
    Backings, Effects, ScreenshotRequest, Window, WindowKey, WindowListRequest, WindowServer,
    screenshot, window_list,
};

/// Where a new window goes on an axis if the app asks for a spot off screen.
const OFF_SCREEN_PLACEMENT: i32 = 120;

/// A title cut to what the socket path carries ([`crate::limits::MAX_TITLE_BYTES`]), at a character boundary.
fn truncated_title(mut title: String) -> String {
    if title.len() > crate::limits::MAX_TITLE_BYTES {
        let mut end = crate::limits::MAX_TITLE_BYTES;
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
    pub(crate) fn set_menu_bar(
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

    /// Whether `client` owns the window `wid` of process `pid`.
    pub(crate) fn owns_window(&self, client: ConnectionId, pid: Pid, wid: WindowId) -> bool {
        self.windows
            .get((pid, wid))
            .is_some_and(|win| win.owner == client)
    }

    /// Change the state as an accepted message says. Returns whether the screen
    /// changed.
    pub(crate) fn apply(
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
            self.stacking.push(key);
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
        let changed = match message {
            C::StatusItem {
                registered: register,
                ..
            } => {
                if register && !status && self.windows.contains(key) {
                    self.stacking.status.push(key);
                } else if !register {
                    self.stacking.status.retain(|&k| k != key);
                    if let Some(win) = self.windows.get_mut(key) {
                        win.status_hidden = false;
                    }
                }
                if register && let Some(win) = self.windows.get_mut(key) {
                    win.level = WindowLevel::Status;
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
            C::AppPolicy(policy) => {
                let ui_element = policy == AppPolicy::UiElement;
                tracing::info!(pid = pid.0, ui_element, "app policy");
                self.sessions.set_ui_element(pid, ui_element);
                false
            }
            C::Create {
                rect, backing_type, ..
            } => {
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
            C::Shape { rect, .. } => {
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
            C::Move { origin, .. } => {
                self.windows.entry(key).rect.origin = origin;
                tracing::info!(
                    pid = pid.0,
                    wid = wid.0,
                    pos = %format_args!("({},{})", origin.x, origin.y),
                    "window moved"
                );
                true
            }
            C::Order {
                place, relative_to, ..
            } => {
                self.order_window(key, place, relative_to, fx);
                true
            }
            C::Title { title, .. } => {
                let win = self.windows.entry(key);
                win.title = truncated_title(title);
                // Mark the extra before its first frame and before AppKit's
                // later status-slot registration can identify it.
                if win.title.starts_with("com.apple.menuextra.") {
                    win.level = WindowLevel::Status;
                }
                tracing::info!(pid = pid.0, wid = wid.0, title = ?win.title, "window titled");
                true
            }
            C::Flush {
                size,
                stride,
                generation,
                frame,
                ..
            } => {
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
            C::Release { .. } => {
                let front = self.is_active_front(key);
                let mach = self
                    .windows
                    .get(key)
                    .is_some_and(|win| self.sessions.is_mach(win.owner));
                if let Some(win) = self.windows.remove(key) {
                    self.release_client_backing(&win, fx);
                    self.spaces.forget_window(wid);
                    if mach {
                        self.backings.discard(key);
                        self.tell_presenter_gone(pid, wid, fx);
                    } else {
                        self.backings.unmap(key);
                    }
                    // The window's structural regions go with it.
                    self.structural.retain(|_, region| region.wid != wid);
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
            C::Level { level, .. } => {
                if let Some(win) = self.windows.get_mut(key) {
                    win.level = if status { WindowLevel::Status } else { level };
                    tracing::info!(
                        pid = pid.0,
                        wid = wid.0,
                        level = i32::from(win.level),
                        "window level set"
                    );
                    true
                } else {
                    false
                }
            }
            C::WindowFade { property, .. } => {
                if let Some(win) = self.windows.get_mut(key) {
                    match property {
                        FadeProperty::OnOrderOut(on) => win.fade_on_order_out = on,
                        FadeProperty::Duration(duration) => win.fade_duration = duration,
                    }
                }
                false
            }
            C::WindowOpacity { opaque, .. } => {
                if let Some(win) = self.windows.get_mut(key) {
                    win.opaque = opaque;
                }
                false
            }
            C::WindowResolution { resolution, .. } => {
                let display = self.display();
                if resolution.get().is_finite()
                    && resolution.get() > 0.0
                    && let Some(win) = self.windows.get_mut(key)
                    && (win.resolution.get() - resolution.get()).abs() > f64::EPSILON
                {
                    win.resolution = resolution;
                    // A late resolution notification can describe the already
                    // presented Dock. Its observer skips identical frames.
                    if win.backing_size
                        != backing_size(win.rect.size, display.window_scale(resolution))
                    {
                        win.backing_size = PixelSize::default();
                        self.backings.unmap(key);
                    }
                }
                false
            }
            C::WindowTags { mask, clear, .. } => {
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
            C::AddToOrderingGroup {
                parent, ordering, ..
            } => {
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
            C::RemoveFromOrderingGroup { .. } => {
                self.groups.detach_from_parent(key);
                tracing::debug!(pid = pid.0, wid = wid.0, "ordering group remove");
                false
            }
            C::DeferredOrdering { .. } => {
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
            C::ActivatePid { target, options } => self.request_activation(pid, target, options, fx),
            C::Screenshot { name, flags } => {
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
            C::WindowList { name } => {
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
            | C::Present
            | C::DockBounds => {
                tracing::debug!("unhandled request pid={pid}");
                false
            }
        };
        if resized {
            self.layout_status(Some(key), fx);
        }
        self.client_backing_resized(key, fx);
        changed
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

    pub(crate) fn dock_bounds(&self) -> DockBounds {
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
