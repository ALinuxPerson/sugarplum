//! A window's life: how it is created, placed, titled, tagged and released.

use sugarplum_models::{
    BackingType, ConnectionId, DesktopPoint, DesktopRect, DisplayUuid, Pid, PixelSize, Seq,
    WindowId, WindowLevel, WindowRole, WindowTags,
};
use sugarplum_protocol::ClientMessage;

use crate::{Backings, ChangeKind, Effects, WindowKey, WindowServer};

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

    /// Record a new window where the app asked for it, or at [`OFF_SCREEN_PLACEMENT`].
    pub(super) fn place_new_window(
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
    pub(super) fn shape_window(&mut self, key: WindowKey, rect: DesktopRect) -> bool {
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
    pub(super) fn move_window(&mut self, key: WindowKey, origin: DesktopPoint) -> bool {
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
    pub(super) fn title_window(&mut self, key: WindowKey, title: String) -> bool {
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

    /// Set or clear bits of a window's tags.
    pub(super) fn set_tags(&mut self, key: WindowKey, mask: WindowTags, clear: bool) -> bool {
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
    pub(super) fn release_window(
        &mut self,
        key: WindowKey,
        status: bool,
        fx: &mut Effects,
    ) -> bool {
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
}
