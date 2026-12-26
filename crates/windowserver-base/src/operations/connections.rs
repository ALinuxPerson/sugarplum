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
        let released = self.windows.remove_owned_by(client);
        tracing::info!(
            cid = client.0,
            pid = pid.0,
            windows = released.len(),
            "window released at disconnect"
        );
        let any_released = !released.is_empty();
        for win in released {
            let key = win.key();
            self.spaces.forget_window(key.1);
            self.groups.detach_all(key);
            self.backings.discard(key);
            fx.events.push(Event::WindowReleased(Box::new(win)));
        }
        if any_released {
            self.stacking.retain(&self.windows);
            self.status_items.retain(|key| self.windows.contains(key));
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
