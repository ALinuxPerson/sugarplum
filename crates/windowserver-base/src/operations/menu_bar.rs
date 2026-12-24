//! The menu bar and its status items: what an app says about its bar, whether it may own one, and where the items go.

use sugarplum_models::{
    ConnectionId, DesktopPoint, MenuBarRecord, OrderPlace, Pid, WindowId, WindowLevel,
};
use sugarplum_protocol::{AppPolicy, ServerMessage};

use crate::{Backings, Effects, WindowKey, WindowServer};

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

    /// Keep whether an app is a UI element, which never owns the menu bar.
    pub(super) fn set_app_policy(&mut self, pid: Pid, policy: AppPolicy) -> bool {
        let ui_element = policy == AppPolicy::UiElement;
        tracing::info!(pid = pid.0, ui_element, "app policy");
        self.sessions.set_ui_element(pid, ui_element);
        false
    }

    /// Register or unregister the window as a status item, and order it in or out.
    pub(super) fn register_status_item(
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
}
