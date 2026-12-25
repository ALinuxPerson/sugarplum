//! The menu bar and its status items: what an app says about its bar, whether it may own one, and where the items go.

use sugarplum_models::{
    ConnectionId, DesktopPoint, MenuBarRecord, OrderPlace, Pid, StatusItemFlags,
    StatusItemRegistration, WindowId, WindowLevel,
};
use sugarplum_protocol::{AppPolicy, ServerMessage};

use crate::status_items::Registered;
use crate::{Backings, ChangeKind, Effects, WindowKey, WindowServer};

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

    /// Make a window a status item of the menu bar, or change how it is one, for a client of Apple's SkyLight. Nothing changes
    /// if `client` may not change the window, or if the item has another priority. Returns whether the screen changed.
    ///
    /// The socket protocol's `StatusItem` does the same with [`StatusItemRegistration::default`], but always tells the client
    /// the item's frame.
    pub fn register_status_item(
        &mut self,
        client: ConnectionId,
        key: WindowKey,
        registration: StatusItemRegistration,
        fx: &mut Effects,
    ) -> bool {
        self.may_change_window(client, key.0, key.1)
            && self.add_status_item(key, registration, false, fx)
    }

    /// Take a window out of the menu bar and order it out, for a client of Apple's SkyLight. Nothing changes if `client` may
    /// not change the window, or if it is no status item. Returns whether the screen changed.
    pub fn unregister_status_item(
        &mut self,
        client: ConnectionId,
        key: WindowKey,
        fx: &mut Effects,
    ) -> bool {
        self.may_change_window(client, key.0, key.1)
            && self.status_items.contains(key)
            && self.remove_status_item(key, fx)
    }

    /// How a status item asked to be placed, or `None` for a window that is not one.
    pub fn status_item(&self, key: WindowKey) -> Option<StatusItemRegistration> {
        self.status_items.get(key).map(|item| item.registration)
    }

    /// Make the window a status item and order it in, or change how it is one. With `answer`, its app is told its frame and it
    /// is ordered in again even if it was one already.
    pub(super) fn add_status_item(
        &mut self,
        key: WindowKey,
        registration: StatusItemRegistration,
        answer: bool,
        fx: &mut Effects,
    ) -> bool {
        let (pid, wid) = key;
        let mut tell = answer;
        if self.windows.contains(key) {
            match self.status_items.register(key, registration) {
                Registered::New => tell = true,
                Registered::Updated => {}
                Registered::Refused => {
                    tracing::debug!(
                        pid = pid.0,
                        wid = wid.0,
                        priority = registration.priority.0,
                        "a status item cannot change its priority"
                    );
                    return false;
                }
            }
        }
        self.change_level(key, WindowLevel::Status);
        self.layout_status(tell.then_some(key), fx);
        if tell {
            self.order_window(key, OrderPlace::Above, WindowId::NONE, fx);
        }
        true
    }

    /// The window is a status item no more: order it out.
    pub(super) fn remove_status_item(&mut self, key: WindowKey, fx: &mut Effects) -> bool {
        self.status_items.remove(key);
        if let Some(win) = self.windows.get_mut(key) {
            win.status_hidden = false;
        }
        self.layout_status(None, fx);
        self.order_window(key, OrderPlace::Out, WindowId::NONE, fx);
        true
    }

    /// Place the status items right to left from the top right corner, and tell the apps whose item
    /// moved or came back. `notify` is told even if its item did not move.
    ///
    /// The items get the rightmost `min(available space, bar width)` points, where the available
    /// space is the one in the record on screen (the whole bar without one). Every item from the
    /// first that does not fit is hidden: neither drawn nor hit, and sent no frame. Items that stay
    /// visible do not move. An item that is shown or hidden is a [`ChangeKind::StatusItemShown`], which comes
    /// before its frame.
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
        for item in self.status_items.iter_mut() {
            let key @ (pid, wid) = item.key;
            let Some(win) = self.windows.get_mut(key) else {
                continue;
            };
            let owner = win.owner;
            fits = fits && used.saturating_add(win.rect.size.width) <= room;
            win.status_hidden = !fits;
            let was_shown = std::mem::replace(&mut item.shown, fits);
            if was_shown != fits
                && !item
                    .registration
                    .flags
                    .contains(StatusItemFlags::UNREPORTED)
            {
                fx.report(ChangeKind::StatusItemShown {
                    key,
                    owner,
                    shown: fits,
                });
            }
            if !fits {
                continue;
            }
            used += win.rect.size.width;
            let slot = DesktopPoint::new(width.saturating_sub(used) as i32, 0);
            if win.rect.origin == slot && notify != Some(key) && was_shown {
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
            fx.send(owner, pid, ServerMessage::StatusFrame(frame));
        }
    }
}
