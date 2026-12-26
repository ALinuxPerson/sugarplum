//! The menu bar and its status items: what an app says about its bar, whether it may own one, and where the items go.

use sugarplum_models::{
    ConnectionId, DesktopPoint, MenuBarRecord, OrderPlace, Pid, StatusItemFlags,
    StatusItemRegistration, WindowId, WindowLevel,
};

use crate::status_items::Registered;
use crate::{Backings, Event, Outgoing, WindowKey, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Keep what `client` says about its menu bar.
    pub(crate) fn set_menu_bar(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        record: MenuBarRecord,
        fx: &mut Outgoing,
    ) {
        // Whoever sends it, the record is kept; only the owner's changes the screen.
        let changed = self.menu_bars.set(client, record);
        if changed {
            fx.redraw = true;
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
    }

    /// Make a window a status item of the menu bar and order it in, or change how it is one. Nothing changes if `client` may not
    /// change the window, or if the item has another priority.
    pub(crate) fn register_status_item(
        &mut self,
        client: ConnectionId,
        key: WindowKey,
        registration: StatusItemRegistration,
        fx: &mut Outgoing,
    ) {
        let (pid, wid) = key;
        if !self.may_change_window(client, pid, wid) {
            return;
        }
        let new = match self.status_items.register(key, registration) {
            Registered::New => true,
            Registered::Updated => false,
            Registered::Refused => {
                tracing::debug!(
                    pid = pid.0,
                    wid = wid.0,
                    priority = registration.priority.0,
                    "a status item cannot change its priority"
                );
                return;
            }
        };
        fx.redraw = true;
        self.scene.change_level(key, WindowLevel::Status);
        self.layout_status(new.then_some(key), fx);
        if new {
            self.order_window(key, OrderPlace::Above, WindowId::NONE, fx);
        }
    }

    /// Take a window out of the menu bar and order it out. Nothing changes if `client` may not change the window, or if it is no
    /// status item.
    pub(crate) fn unregister_status_item(
        &mut self,
        client: ConnectionId,
        key: WindowKey,
        fx: &mut Outgoing,
    ) {
        if !self.may_change_window(client, key.0, key.1) || !self.status_items.contains(key) {
            return;
        }
        self.status_items.remove(key);
        if let Some(win) = self.scene.get_mut(key) {
            win.status_hidden = false;
        }
        self.layout_status(None, fx);
        self.order_window(key, OrderPlace::Out, WindowId::NONE, fx);
    }

    /// How a status item asked to be placed, or `None` for a window that is not one.
    pub fn status_item(&self, key: WindowKey) -> Option<StatusItemRegistration> {
        self.status_items.get(key).map(|item| item.registration)
    }

    /// Place the status items right to left from the top right corner, and tell the apps whose item
    /// moved or came back. `notify` is told even if its item did not move.
    ///
    /// The items get the rightmost `min(available space, bar width)` points, where the available
    /// space is the one in the record on screen (the whole bar without one). Every item from the
    /// first that does not fit is hidden: neither drawn nor hit, and sent no frame. Items that stay
    /// visible do not move. An item that is shown or hidden is an [`Event::StatusItemShown`], which comes
    /// before its [`Event::StatusItemPlaced`]. An item that moves takes the windows of its movement group
    /// along, except other items.
    pub(crate) fn layout_status(&mut self, notify: Option<WindowKey>, fx: &mut Outgoing) {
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
        let mut moved = Vec::new();
        for item in self.status_items.iter_mut() {
            let key @ (pid, wid) = item.key;
            let Some(win) = self.scene.get_mut(key) else {
                continue;
            };
            let (owner, frame) = (win.owner(), win.rect());
            fits = fits && used.saturating_add(frame.size.width) <= room;
            win.status_hidden = !fits;
            let was_shown = std::mem::replace(&mut item.shown, fits);
            if was_shown != fits
                && !item
                    .registration
                    .flags
                    .contains(StatusItemFlags::UNREPORTED)
            {
                fx.events.push(Event::StatusItemShown {
                    key,
                    owner,
                    shown: fits,
                });
            }
            if !fits {
                continue;
            }
            used += frame.size.width;
            let slot = DesktopPoint::new(width.saturating_sub(used) as i32, 0);
            if frame.origin == slot && notify != Some(key) && was_shown {
                continue;
            }
            let Some(rect) = self.scene.move_to(key, slot) else {
                continue;
            };
            tracing::info!(
                pid = pid.0,
                wid = wid.0,
                x = rect.origin.x,
                width = rect.size.width,
                "status frame"
            );
            fx.events.push(Event::StatusItemPlaced { key, owner, rect });
            if frame.origin != slot {
                moved.push((key, frame.origin, slot));
            }
        }
        for (item, from, to) in moved {
            let is_item = |key| self.status_items.contains(key);
            for key in self.scene.moving_with(item, is_item) {
                let Some(origin) = self.scene.get(key).map(|win| win.rect().origin) else {
                    continue;
                };
                // A client chooses where a window is, up to the last point that fits.
                let origin = DesktopPoint::new(
                    origin.x.saturating_add(to.x.saturating_sub(from.x)),
                    origin.y.saturating_add(to.y.saturating_sub(from.y)),
                );
                self.scene.move_to(key, origin);
                fx.redraw = true;
                tracing::info!(
                    pid = key.0.0,
                    wid = key.1.0,
                    pos = %format_args!("({},{})", origin.x, origin.y),
                    item = item.1.0,
                    "window moved with a status item"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{
        DesktopLength, DesktopRect, FrontOptions, StatusItemFlags, StatusItemPriority,
    };

    use super::*;
    use crate::skylight::request::tests::{NoPixels, server};

    type Server = WindowServer<NoPixels>;

    /// A connection with an item's window of 60 points that is not in the bar yet.
    fn item_window(server: &mut Server, pid: u32) -> (ConnectionId, WindowKey) {
        let (client, pid) = (server.connect(None).unwrap(), Pid(pid));
        assert!(server.register(client, pid));
        let mut fx = Outgoing::default();
        let bounds = DesktopRect::new(0, 0, 60, 24);
        let wid = server.create_window(client, pid, bounds, &mut fx);
        (client, (pid, wid.expect("created")))
    }

    fn register(
        server: &mut Server,
        (client, item): (ConnectionId, WindowKey),
        registration: StatusItemRegistration,
    ) -> Outgoing {
        let mut fx = Outgoing::default();
        server.register_status_item(client, item, registration, &mut fx);
        fx
    }

    /// The items that were given a place, and their owners.
    fn status_frames(fx: &Outgoing) -> Vec<(ConnectionId, WindowKey)> {
        fx.events
            .iter()
            .filter_map(|event| match *event {
                Event::StatusItemPlaced { key, owner, .. } => Some((owner, key)),
                _ => None,
            })
            .collect()
    }

    /// The items that were shown or hidden, and how many items were given a place before each.
    fn shown_reports(fx: &Outgoing) -> Vec<(usize, WindowKey, ConnectionId, bool)> {
        let mut placed = 0;
        let mut reports = Vec::new();
        for event in &fx.events {
            match *event {
                Event::StatusItemPlaced { .. } => placed += 1,
                Event::StatusItemShown { key, owner, shown } => {
                    reports.push((placed, key, owner, shown));
                }
                _ => {}
            }
        }
        reports
    }

    /// The order of the events for all items, before the apps are told of every one that is shown first.
    #[test]
    fn an_item_that_is_shown_or_hidden_is_reported_before_its_frame_unless_it_asked_not_to_be() {
        let mut server = server();
        let (owner, pid) = (server.connect(None).unwrap(), Pid(10));
        assert!(server.register(owner, pid));
        server.request_activation(pid, pid, FrontOptions::empty(), &mut Outgoing::default());
        let set_space = |server: &mut Server, space| {
            let mut fx = Outgoing::default();
            let record = MenuBarRecord {
                available_space: Some(DesktopLength::new(space)),
                ..MenuBarRecord::default()
            };
            server.set_menu_bar(owner, pid, record, &mut fx);
            fx
        };
        let loud = item_window(&mut server, 20);
        let quiet = item_window(&mut server, 30);
        let plain = item_window(&mut server, 40);
        let report = |(client, item): (ConnectionId, WindowKey), position, shown| {
            (position, item, client, shown)
        };

        let fx = register(&mut server, loud, StatusItemRegistration::default());
        assert_eq!(shown_reports(&fx), [report(loud, 0, true)]);
        assert_eq!(status_frames(&fx).len(), 1);
        let unreported = StatusItemRegistration {
            flags: StatusItemFlags::UNREPORTED,
            ..StatusItemRegistration::default()
        };
        let fx = register(&mut server, quiet, unreported);
        assert_eq!(shown_reports(&fx), []);
        assert_eq!(status_frames(&fx).len(), 1);
        let fx = register(&mut server, plain, StatusItemRegistration::default());
        assert_eq!(shown_reports(&fx), [report(plain, 0, true)]);

        // Room for none: no message says so, only the reports.
        let fx = set_space(&mut server, 0);
        assert_eq!(
            shown_reports(&fx),
            [report(loud, 0, false), report(plain, 0, false)]
        );
        assert!(status_frames(&fx).is_empty());
        let fx = set_space(&mut server, 0);
        assert_eq!(shown_reports(&fx), []);

        // All come back, each report before the frame of its item.
        let fx = set_space(&mut server, 1000);
        assert_eq!(
            shown_reports(&fx),
            [report(loud, 0, true), report(plain, 2, true)]
        );
        assert_eq!(status_frames(&fx).len(), 3);

        // An item that does not fit when it registers was never shown, so nothing is reported.
        let _ = set_space(&mut server, 180);
        let late = item_window(&mut server, 50);
        let fx = register(&mut server, late, StatusItemRegistration::default());
        assert_eq!(shown_reports(&fx), []);
        assert!(status_frames(&fx).is_empty());
    }

    #[test]
    fn what_is_attached_to_an_item_moves_with_it_at_any_depth() {
        let mut server = server();
        let first = item_window(&mut server, 20);
        let (client, item) = item_window(&mut server, 30);
        let pid = item.0;
        let mut window = |x, y| {
            let bounds = DesktopRect::new(x, y, 100, 200);
            let wid = server.create_window(client, pid, bounds, &mut Outgoing::default());
            (pid, wid.expect("created"))
        };
        let [menu, submenu, far, alone] =
            [(10, 24), (110, 40), (i32::MIN, 24), (300, 24)].map(|(x, y)| window(x, y));
        // Another item of the same app, which has a menu of its own.
        let [second, second_menu] = [window(0, 0), window(500, 24)];
        for (parent, member) in [
            (item, menu),
            (menu, submenu),
            (item, far),
            (item, second),
            (second, second_menu),
        ] {
            server.add_to_movement_group(client, pid, parent.1, member.1);
        }
        let origins = |server: &Server| {
            [item, menu, submenu, far, alone, second, second_menu]
                .map(|key| server.window(key).unwrap().rect().origin.x)
        };
        // An item that registers moves to its first place, 1220 of 1280 points, from 0.
        let fx = register(
            &mut server,
            (client, item),
            StatusItemRegistration::default(),
        );
        assert!(fx.redraw);
        assert_eq!(
            origins(&server),
            [1220, 1230, 1330, i32::MIN + 1220, 300, 1220, 1720]
        );
        // The next one is left of it: it takes its own menu along, and the first stays.
        let _ = register(
            &mut server,
            (client, second),
            StatusItemRegistration::default(),
        );
        assert_eq!(
            origins(&server),
            [1220, 1230, 1330, i32::MIN + 1220, 300, 1120, 1620]
        );
        // An item to the right of both pushes them 60 points to the left, each with what is attached to it.
        let right = StatusItemRegistration {
            priority: StatusItemPriority(StatusItemPriority::ORDINARY.0 + 1),
            ..StatusItemRegistration::default()
        };
        let _ = register(&mut server, first, right);
        assert_eq!(
            origins(&server),
            [1160, 1170, 1270, i32::MIN + 1160, 300, 1060, 1560]
        );
        // An app that moves a window moves that one only, and an item not at all.
        let mut fx = Outgoing::default();
        server.move_window(menu, DesktopPoint::new(5, 30), &mut fx);
        server.move_window(item, DesktopPoint::new(5, 30), &mut fx);
        assert_eq!(
            origins(&server),
            [1160, 5, 1270, i32::MIN + 1160, 300, 1060, 1560]
        );
    }
}
