//! What goes with a connection when it closes.

use sugarplum_models::ConnectionId;

use crate::{Backings, Event, Outgoing, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Remove a connection and its windows.
    pub(crate) fn remove_connection(&mut self, client: ConnectionId, fx: &mut Outgoing) {
        let Some(pid) = self.connections.disconnect(client) else {
            return;
        };
        self.universal_owner.take_if(|owner| *owner == client);
        self.dock_place.take_if(|(owner, _)| *owner == client);
        self.spaces.forget_connection(client);
        self.background.remove_client(client);
        self.key_focus_disconnected(client, fx);
        let bar_changed = self.menu_bars.disconnect(client);
        if bar_changed {
            fx.redraw = true;
        }
        let released = self.scene.remove_owned_by(client);
        tracing::info!(
            cid = client.0,
            pid = pid.0,
            windows = released.len(),
            "window released at disconnect"
        );
        let any_released = !released.is_empty();
        for win in released {
            self.forget_window(win, fx);
        }
        if any_released {
            fx.redraw = true;
        }
        if any_released || bar_changed {
            self.layout_status(None, fx);
        }
        if !self.connections.is_connected(pid) {
            fx.events.push(Event::ProcessLeft(pid));
            if self.focus.active() == Some(pid) {
                self.focus.front_left();
                if let Some((next, _)) = self.front_window() {
                    self.activate(next, fx);
                } else {
                    self.key_focus_front_changed(fx);
                }
                fx.redraw = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{
        DesktopRect, DisplayUuid, FrontOptions, HostTime, OrderPlace, Pid, StatusItemRegistration,
        WindowId, WindowLevel, WindowRole, WindowTags, XkbKeycode,
    };

    use super::*;
    use crate::skylight::request::tests::{NoPixels, server};
    use crate::{Input, WindowKey};

    #[test]
    fn a_window_that_is_released_or_loses_its_connection_is_forgotten_everywhere() {
        type Go = fn(&mut WindowServer<NoPixels>, ConnectionId, WindowKey, &mut Outgoing);
        let ways: [Go; 2] = [
            |server, _, key, fx| server.release_window(key, fx),
            |server, client, _, fx| server.remove_connection(client, fx),
        ];
        for go in ways {
            let mut server = server();
            let client = server.connect().unwrap();
            let pid = Pid(10);
            assert!(server.register(client, pid));
            let mut fx = Outgoing::default();
            let bounds = DesktopRect::new(0, 0, 60, 24);
            let wid = server.create_window(client, pid, bounds, &mut fx).unwrap();
            let key = (pid, wid);
            server.register_status_item(client, key, StatusItemRegistration::default(), &mut fx);
            assert!(server.set_role_window(DisplayUuid::MAIN, WindowRole::Desktop, wid));
            server.focus.click(key, true);
            server.focus.wait_for_click(Some(key));
            assert_eq!(server.focus.key_window(), Some(key));

            let mut fx = Outgoing::default();
            go(&mut server, client, key, &mut fx);
            assert!(server.window(key).is_none());
            assert!(server.status_item(key).is_none());
            assert_eq!(
                server.role_window(DisplayUuid::MAIN, WindowRole::Desktop),
                None
            );
            assert_eq!(server.focus.key_window(), None);
            assert_eq!(server.focus.take_pending_click(), None);
            let is_release = |event: &&Event| matches!(event, Event::WindowReleased(_));
            assert_eq!(fx.events.iter().filter(is_release).count(), 1);
        }
    }

    /// A window at or above the Dock's level does not bring its app to the front when the front app closes, but a panel there
    /// can have the keys.
    #[test]
    fn a_clicked_panel_keeps_the_keys_when_the_front_app_closes_and_no_other_follows() {
        let mut server = server();
        let [front, other] = [10, 20].map(|pid| {
            let client = server.connect().unwrap();
            assert!(server.register(client, Pid(pid)));
            client
        });
        let mut fx = Outgoing::default();
        server.request_activation(Pid(10), Pid(10), FrontOptions::empty(), &mut fx);
        let bounds = DesktopRect::new(0, 0, 60, 24);
        let wid = server.create_window(other, Pid(20), bounds, &mut fx);
        let panel = (Pid(20), wid.expect("created"));
        server.order_window(panel, OrderPlace::Above, WindowId::NONE, &mut fx);
        server.mark_presented(panel);
        server.set_window_tags(panel, WindowTags::PREVENTS_ACTIVATION, false);
        assert!(server.complete_click(panel, &mut fx));
        server.set_window_level(panel, WindowLevel::PopUpMenu, &mut fx);
        assert_eq!(server.active_pid(), Some(Pid(10)));

        server.remove_connection(front, &mut Outgoing::default());
        assert_eq!(server.active_pid(), None);
        assert_eq!(server.key_focus_window(), Some(panel));
        let (code, down) = (XkbKeycode(38), true);
        let typed = server.route_input(Input::Key { code, down }, HostTime::from_nanos(1));
        assert!(
            matches!(typed.events[..], [Event::Input { to, .. }] if to == other),
            "{typed:?}"
        );
        assert_eq!(server.active_pid(), None);
    }
}
