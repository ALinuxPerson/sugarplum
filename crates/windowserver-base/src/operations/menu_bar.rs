//! The menu bar and its status items: what an app says about its bar, whether it may own one, and where the items go.

use sugarplum_models::{
    ConnectionId, DesktopPoint, MenuBarRecord, OrderPlace, Pid, StatusItemFlags,
    StatusItemRegistration, WindowId, WindowLevel,
};

use crate::status_items::Registered;
use crate::{Backings, Effects, Event, WindowKey, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Keep what `client` says about its menu bar.
    pub fn set_menu_bar(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        record: MenuBarRecord,
        fx: &mut Effects,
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
    pub fn register_status_item(
        &mut self,
        client: ConnectionId,
        key: WindowKey,
        registration: StatusItemRegistration,
        fx: &mut Effects,
    ) {
        if self.may_change_window(client, key.0, key.1) {
            self.add_status_item(key, registration, false, fx);
        }
    }

    /// Take a window out of the menu bar and order it out. Nothing changes if `client` may not change the window, or if it is no
    /// status item.
    pub fn unregister_status_item(
        &mut self,
        client: ConnectionId,
        key: WindowKey,
        fx: &mut Effects,
    ) {
        if self.may_change_window(client, key.0, key.1) && self.status_items.contains(key) {
            self.remove_status_item(key, fx);
        }
    }

    /// How a status item asked to be placed, or `None` for a window that is not one.
    pub fn status_item(&self, key: WindowKey) -> Option<StatusItemRegistration> {
        self.status_items.get(key).map(|item| item.registration)
    }

    /// Make the window a status item and order it in, or change how it is one. With `answer`, its app is told its frame and it
    /// is ordered in again even if it was one already.
    pub(crate) fn add_status_item(
        &mut self,
        key: WindowKey,
        registration: StatusItemRegistration,
        answer: bool,
        fx: &mut Effects,
    ) {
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
                    return;
                }
            }
        }
        fx.redraw = true;
        self.change_level(key, WindowLevel::Status);
        self.layout_status(tell.then_some(key), fx);
        if tell {
            self.order_window(key, OrderPlace::Above, WindowId::NONE, fx);
        }
    }

    /// The window is a status item no more: order it out.
    pub(crate) fn remove_status_item(&mut self, key: WindowKey, fx: &mut Effects) {
        self.status_items.remove(key);
        if let Some(win) = self.windows.get_mut(key) {
            win.status_hidden = false;
        }
        self.layout_status(None, fx);
        self.order_window(key, OrderPlace::Out, WindowId::NONE, fx);
    }

    /// Place the status items right to left from the top right corner, and tell the apps whose item
    /// moved or came back. `notify` is told even if its item did not move.
    ///
    /// The items get the rightmost `min(available space, bar width)` points, where the available
    /// space is the one in the record on screen (the whole bar without one). Every item from the
    /// first that does not fit is hidden: neither drawn nor hit, and sent no frame. Items that stay
    /// visible do not move. An item that is shown or hidden is an [`Event::StatusItemShown`], which comes
    /// before its [`Event::StatusItemPlaced`].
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
                fx.events.push(Event::StatusItemShown {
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
            let rect = win.rect;
            tracing::info!(
                pid = pid.0,
                wid = wid.0,
                x = rect.origin.x,
                width = rect.size.width,
                "status frame"
            );
            fx.events.push(Event::StatusItemPlaced { key, owner, rect });
        }
    }
}
