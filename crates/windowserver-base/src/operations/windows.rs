//! A window's life: how it is created, placed, titled, tagged and released.

use sugarplum_models::{
    BackingType, ConnectionId, DesktopPoint, DesktopRect, DesktopSize, DisplayUuid, Pid, PixelSize,
    WindowId, WindowLevel, WindowRole, WindowTags,
};

use crate::{Backings, Effects, Event, Window, WindowKey, WindowServer};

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
    /// Create a window for `client` where it asks for it, or at 120, 120 if that is off screen, on top of the windows of the
    /// default level. The window is on screen from its first frame, unless it is ordered out before. `None` if the client has
    /// the most windows it may.
    pub fn create_window(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        rect: DesktopRect,
        backing_type: BackingType,
        fx: &mut Effects,
    ) -> Option<WindowId> {
        let wid = self.windows.allocate(client)?;
        let key = (pid, wid);
        // The stack takes a window that is not recorded yet for one of the default level, which it will have.
        self.stacking.push(key, &self.windows);
        let desktop = self.config.desktop;
        let place = |pos: i32, extent: u32| {
            if (0..i64::from(extent)).contains(&i64::from(pos)) {
                pos
            } else {
                OFF_SCREEN_PLACEMENT
            }
        };
        let win = self.windows.entry(key);
        win.owner = client;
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
        fx.redraw = true;
        Some(wid)
    }

    /// [`Self::create_window`], but the window is not on screen until the client orders it in: a frame that arrives first is
    /// stored, not mapped.
    pub fn create_window_ordered_out(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        rect: DesktopRect,
        backing_type: BackingType,
        fx: &mut Effects,
    ) -> Option<WindowId> {
        let wid = self.create_window(client, pid, rect, backing_type, fx)?;
        if let Some(win) = self.windows.get_mut((pid, wid)) {
            win.ordered = Some(false);
        }
        Some(wid)
    }

    /// Give a window another size where it is. A new size drops its pixels, and the menu bar is laid out again if the window is
    /// a status item.
    pub fn resize_window(&mut self, key: WindowKey, size: DesktopSize, fx: &mut Effects) {
        if let Some(origin) = self.windows.get(key).map(|win| win.rect.origin) {
            self.shape_window(key, DesktopRect { origin, size }, fx);
        }
    }

    /// Give a window a new frame. A new size drops its pixels. A status item stays in its place in the menu bar, which is laid
    /// out again if the item has another size.
    pub(crate) fn shape_window(&mut self, key: WindowKey, mut rect: DesktopRect, fx: &mut Effects) {
        let (pid, wid) = key;
        let status = self.status_items.contains(key);
        let Some(win) = self.windows.get_mut(key) else {
            return;
        };
        let pixels_before = win.pixel_size();
        let resized = win.rect.size != rect.size;
        if resized {
            win.backing_size = PixelSize::default();
            self.backings.unmap(key);
        }
        if status {
            rect.origin = win.rect.origin;
        }
        win.rect = rect;
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            pos = %format_args!("({},{})", rect.origin.x, rect.origin.y),
            size = %format_args!("{}x{}", rect.size.width, rect.size.height),
            "window shaped"
        );
        fx.redraw = true;
        if status && resized {
            self.layout_status(Some(key), fx);
        }
        self.report_new_size(key, pixels_before, fx);
    }

    /// Report a window whose size in pixels is no longer the one it had `before`.
    pub(super) fn report_new_size(&self, key: WindowKey, before: PixelSize, fx: &mut Effects) {
        if let Some(size) = self.windows.get(key).map(Window::pixel_size)
            && size != before
        {
            fx.events.push(Event::WindowResized { key, size });
        }
    }

    /// Move a window. A status item stays in its place in the menu bar.
    pub fn move_window(&mut self, key: WindowKey, mut origin: DesktopPoint, fx: &mut Effects) {
        let (pid, wid) = key;
        let status = self.status_items.contains(key);
        let Some(win) = self.windows.get_mut(key) else {
            return;
        };
        if status {
            origin = win.rect.origin;
        }
        win.rect.origin = origin;
        fx.redraw = true;
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            pos = %format_args!("({},{})", origin.x, origin.y),
            "window moved"
        );
    }

    /// Title a window.
    pub fn set_window_title(&mut self, key: WindowKey, title: String, fx: &mut Effects) {
        let (pid, wid) = key;
        let Some(win) = self.windows.get_mut(key) else {
            return;
        };
        fx.redraw = true;
        win.title = truncated_title(title);
        tracing::info!(pid = pid.0, wid = wid.0, title = ?win.title, "window titled");
        // Mark the extra before its first frame and before AppKit's
        // later status-slot registration can identify it.
        if win.title.starts_with("com.apple.menuextra.") {
            self.change_level(key, WindowLevel::Status);
        }
    }

    /// Set the bits of `mask` in a window's tags, or clear them.
    pub fn set_window_tags(&mut self, key: WindowKey, mask: WindowTags, clear: bool) {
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

    /// Remove a window and everything kept about it.
    pub fn release_window(&mut self, key: WindowKey, fx: &mut Effects) {
        let (pid, wid) = key;
        let status = self.status_items.contains(key);
        let front = self.is_active_front(key);
        if let Some(win) = self.windows.remove(key) {
            fx.events.push(Event::WindowReleased {
                key,
                owner: win.owner,
            });
            self.spaces.forget_window(wid);
            self.drop_buffer(key, self.sessions.buffers_of(win.owner));
        }
        if status {
            self.status_items.remove(key);
            self.layout_status(None, fx);
        }
        self.stacking.remove(key);
        self.groups.detach_all(key);
        self.forget_input_focus(key);
        tracing::info!(pid = pid.0, wid = wid.0, "window released");
        self.pass_focus_on(front, fx);
        fx.redraw = true;
    }
}
