//! A window's life: how it is created, placed, titled, tagged and released.

use sugarplum_models::{
    ConnectionId, DesktopPoint, DesktopRect, DesktopSize, DisplayUuid, Pid, WindowId, WindowRole,
    WindowTags,
};

use crate::{Backings, Event, Outgoing, Window, WindowKey, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Create a window for `client` where it asks for it, on screen or not, on top of the windows of the default level. It is
    /// shown once it is ordered in, with the frames it was given before. `None` once window numbers run out.
    pub(crate) fn create_window(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        rect: DesktopRect,
        fx: &mut Outgoing,
    ) -> Option<WindowId> {
        let wid = self.scene.create(client, pid, rect)?;
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            pos = %format_args!("({},{})", rect.origin.x, rect.origin.y),
            size = %format_args!("{}x{}", rect.size.width, rect.size.height),
            "window created"
        );
        fx.redraw = true;
        Some(wid)
    }

    /// Give a window another size where it is. A new size drops its pixels, and the menu bar is laid out again if the window is
    /// a status item.
    pub(crate) fn resize_window(&mut self, key: WindowKey, size: DesktopSize, fx: &mut Outgoing) {
        let (pid, wid) = key;
        let origin = self.scene.get(key).map(|win| win.rect().origin);
        let (Some(origin), Some(change)) = (origin, self.scene.resize(key, size)) else {
            return;
        };
        if change.frame_dropped {
            self.backings.unmap(key);
        }
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            pos = %format_args!("({},{})", origin.x, origin.y),
            size = %format_args!("{}x{}", size.width, size.height),
            "window shaped"
        );
        fx.redraw = true;
        if change.frame_dropped && self.status_items.contains(key) {
            self.layout_status(Some(key), fx);
        }
        if let Some(size) = change.pixels {
            fx.events.push(Event::WindowResized { key, size });
        }
    }

    /// Move a window as its app asks: alone, without those that are attached to it in a movement group, as on Big Sur. A status
    /// item stays in its place in the menu bar.
    pub(crate) fn move_window(&mut self, key: WindowKey, origin: DesktopPoint, fx: &mut Outgoing) {
        let (pid, wid) = key;
        let Some(win) = self.scene.get(key) else {
            return;
        };
        let origin = if self.status_items.contains(key) {
            win.rect().origin
        } else {
            origin
        };
        self.scene.move_to(key, origin);
        fx.redraw = true;
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            pos = %format_args!("({},{})", origin.x, origin.y),
            "window moved"
        );
    }

    /// Attach the window `member` to `parent`, with which it moves from then on. Nothing changes if `client` may not change both,
    /// or if [`Scene::join_movement_group`](crate::scene::Scene::join_movement_group) refuses.
    pub(crate) fn add_to_movement_group(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        parent: WindowId,
        member: WindowId,
    ) {
        let attached = self.may_change_window(client, pid, parent)
            && self.may_change_window(client, pid, member)
            && self.scene.join_movement_group((pid, parent), (pid, member));
        tracing::debug!(
            pid = pid.0,
            parent = parent.0,
            member = member.0,
            attached,
            "movement group add"
        );
    }

    /// Detach the window `member` from `parent`. Nothing changes if `client` may not change both, or if it is not attached to
    /// that one.
    pub(crate) fn remove_from_movement_group(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        parent: WindowId,
        member: WindowId,
    ) {
        let detached = self.may_change_window(client, pid, parent)
            && self.may_change_window(client, pid, member)
            && self
                .scene
                .leave_movement_group((pid, parent), (pid, member));
        tracing::debug!(
            pid = pid.0,
            parent = parent.0,
            member = member.0,
            detached,
            "movement group remove"
        );
    }

    /// Detach every window attached to `parent`. Nothing changes if `client` may not change that one.
    pub(crate) fn clear_movement_group(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        parent: WindowId,
    ) {
        let detached = if self.may_change_window(client, pid, parent) {
            self.scene.clear_movement_group((pid, parent))
        } else {
            0
        };
        tracing::debug!(
            pid = pid.0,
            parent = parent.0,
            detached,
            "movement group clear"
        );
    }

    /// Title a window. The title is kept whole: whoever takes it from a client bounds its length.
    pub(crate) fn set_window_title(&mut self, key: WindowKey, title: String, fx: &mut Outgoing) {
        let (pid, wid) = key;
        let Some(win) = self.scene.get_mut(key) else {
            return;
        };
        fx.redraw = true;
        win.title = title;
        tracing::info!(pid = pid.0, wid = wid.0, title = ?win.title, "window titled");
    }

    /// How many windows a connection has.
    pub fn connection_windows(&self, client: ConnectionId) -> usize {
        self.scene
            .iter()
            .filter(|win| win.owner() == client)
            .count()
    }

    /// Set the bits of `mask` in a window's tags, or clear them.
    pub(crate) fn set_window_tags(&mut self, key: WindowKey, mask: WindowTags, clear: bool) {
        let (pid, wid) = key;
        if let Some(win) = self.scene.get_mut(key) {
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
    pub(crate) fn set_role_window(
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
    pub(crate) fn release_window(&mut self, key: WindowKey, fx: &mut Outgoing) {
        let (pid, wid) = key;
        let status = self.status_items.contains(key);
        let front = self.is_active_front(key);
        if let Some(win) = self.scene.remove(key) {
            self.forget_window(win, fx);
        }
        if status {
            self.layout_status(None, fx);
        }
        tracing::info!(pid = pid.0, wid = wid.0, "window released");
        self.pass_focus_on(front, fx);
        fx.redraw = true;
    }

    /// A window left the scene: forget its Space, pixels, status item and input focus. Laying out the menu bar and passing the
    /// focus on are up to the caller. Its memory objects and structural regions go later, when [`Event::WindowReleased`] is
    /// handled (`window_released` in `server.rs`).
    pub(crate) fn forget_window(&mut self, win: Window, fx: &mut Outgoing) {
        let key = win.key();
        self.spaces.forget_window(key.1);
        self.backings.discard(key);
        self.status_items.remove(key);
        self.focus.forget_window(key);
        fx.events.push(Event::WindowReleased(Box::new(win)));
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{PixelScale, PixelSize, StatusItemRegistration};

    use super::*;
    use crate::skylight::request::tests::{NoPixels, server};

    /// A session with a window of 50 by 40 points.
    fn server_with_window() -> (WindowServer<NoPixels>, WindowKey) {
        let mut server = server();
        let app = server.connect(None).unwrap();
        assert!(server.register(app, Pid(10)));
        let bounds = DesktopRect::new(0, 0, 50, 40);
        let wid = server.create_window(app, Pid(10), bounds, &mut Outgoing::default());
        (server, (Pid(10), wid.expect("created")))
    }

    #[test]
    fn a_new_size_in_pixels_is_reported_and_one_that_stays_is_not() {
        fn act(call: impl FnOnce(&mut Outgoing)) -> Outgoing {
            let mut fx = Outgoing::default();
            call(&mut fx);
            fx
        }

        /// The sizes in pixels that windows were reported to have.
        fn new_sizes(fx: &Outgoing) -> Vec<(WindowKey, PixelSize)> {
            fx.events
                .iter()
                .filter_map(|event| match *event {
                    Event::WindowResized { key, size } => Some((key, size)),
                    _ => None,
                })
                .collect()
        }

        let (mut server, window) = server_with_window();
        let size = DesktopSize::new(60, 30);
        let fx = act(|fx| server.resize_window(window, size, fx));
        assert_eq!(new_sizes(&fx), [(window, PixelSize::new(60, 30))]);
        let same = act(|fx| server.resize_window(window, size, fx));
        assert!(same.redraw && new_sizes(&same).is_empty());
        let fx = act(|fx| server.set_window_resolution(window, PixelScale::new(2.0), fx));
        assert_eq!(new_sizes(&fx), [(window, PixelSize::new(120, 60))]);
        assert!(!fx.redraw);
        let moved = act(|fx| server.move_window(window, DesktopPoint::new(5, 5), fx));
        assert!(moved.redraw && moved.events.is_empty());
    }

    #[test]
    fn a_status_item_that_is_resized_gets_its_place_before_its_new_size_is_reported() {
        let (mut server, item) = server_with_window();
        let owner = server.window(item).unwrap().owner();
        let registration = StatusItemRegistration::default();
        server.register_status_item(owner, item, registration, &mut Outgoing::default());
        let mut fx = Outgoing::default();
        server.resize_window(item, DesktopSize::new(60, 40), &mut fx);
        assert!(
            matches!(
                fx.events[..],
                [Event::StatusItemPlaced { .. }, Event::WindowResized { .. }]
            ),
            "{:?}",
            fx.events
        );
    }

    /// Those past the 64th are in no message.
    #[test]
    fn a_window_has_128_tags() {
        let (mut server, window) = server_with_window();
        let mut set = [0; 16];
        set[0] = 0b110;
        set[15] = 0xff;
        let mut clear = [0; 16];
        clear[0] = 0b010;
        server.set_window_tags(window, WindowTags(set), false);
        server.set_window_tags(window, WindowTags(clear), true);
        let mut expected_tags = [0; 16];
        expected_tags[0] = 4;
        expected_tags[15] = 255;
        assert_eq!(
            server.window(window).unwrap().tags(),
            WindowTags(expected_tags)
        );
    }
}
