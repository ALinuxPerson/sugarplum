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
            if self.connections.active == Some(pid) {
                self.connections.active = None;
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
    use sugarplum_models::{DesktopRect, DisplayUuid, Pid, StatusItemRegistration, WindowRole};

    use super::*;
    use crate::WindowKey;
    use crate::skylight::request::tests::{NoPixels, server};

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
            server.connections.key_focus = Some(key);
            server.connections.pending_click = Some(key);

            let mut fx = Outgoing::default();
            go(&mut server, client, key, &mut fx);
            assert!(server.window(key).is_none());
            assert!(server.status_item(key).is_none());
            assert_eq!(
                server.role_window(DisplayUuid::MAIN, WindowRole::Desktop),
                None
            );
            assert_eq!(server.connections.key_focus, None);
            assert_eq!(server.connections.pending_click, None);
            let is_release = |event: &&Event| matches!(event, Event::WindowReleased(_));
            assert_eq!(fx.events.iter().filter(is_release).count(), 1);
        }
    }
}
