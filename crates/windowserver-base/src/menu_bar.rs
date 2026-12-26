//! The menu bar WindowServer draws from what the apps say in `SLSSetMenuBars`.

use std::collections::BTreeMap;

use color::Rgba8;
use sugarplum_models::{
    ConnectionId, DesktopRect, MENU_BAR_HEIGHT, MenuBarRecord, MenuBarRect, WindowId,
};

use crate::WindowKey;

/// What the compositor draws for the menu bar, below every window above the Dock's level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuBarView {
    /// The bar: the desktop's width, [`MENU_BAR_HEIGHT`] points high (less on a shorter desktop), at the
    /// top left corner.
    pub rect: DesktopRect,
    /// The app window holding the titles, drawn over the bar. Its texture is the renderer's.
    pub image: Option<WindowKey>,
    /// The highlighted title, in bar points: a pill goes behind it.
    pub highlight: Option<MenuBarRect>,
    /// The title material's tint. Stored for later; nothing draws with it yet.
    pub tint: Option<Rgba8>,
    /// Whether the app lays it out from right to left.
    pub rtl: bool,
}

/// The bar records and who owns the bar.
#[derive(Default)]
pub(crate) struct MenuBars {
    /// The latest record of every connection that sent one, whoever owns the bar.
    records: BTreeMap<ConnectionId, MenuBarRecord>,
    /// The connection of the last regular app that was activated. A message never changes it.
    owner: Option<ConnectionId>,
    /// The connection whose record is on screen: the owner's once it has one, until then the
    /// owner before it, so the bar is never blanked on purpose.
    shown: Option<ConnectionId>,
}

impl MenuBars {
    /// Keep a connection's latest record. Returns whether what is on screen changes.
    pub fn set(&mut self, client: ConnectionId, record: MenuBarRecord) -> bool {
        let changed = self.records.insert(client, record) != Some(record);
        if self.owner == Some(client) {
            self.shown = Some(client);
        }
        changed && self.shown == Some(client)
    }

    /// Make a connection the owner. Returns whether it was not already.
    pub fn set_owner(&mut self, client: ConnectionId) -> bool {
        if self.owner == Some(client) {
            return false;
        }
        self.owner = Some(client);
        if self.records.contains_key(&client) {
            self.shown = Some(client);
        }
        true
    }

    /// Drop a connection's record and ownership. Returns whether the screen changes.
    pub fn disconnect(&mut self, client: ConnectionId) -> bool {
        let had = self.records.remove(&client).is_some();
        if self.owner == Some(client) {
            self.owner = None;
        }
        let was_shown = self.shown == Some(client);
        if was_shown {
            self.shown = None;
        }
        had && was_shown
    }

    pub const fn owner(&self) -> Option<ConnectionId> {
        self.owner
    }

    /// The record on screen and its connection.
    pub fn shown(&self) -> Option<(ConnectionId, &MenuBarRecord)> {
        let client = self.shown?;
        Some((client, self.records.get(&client)?))
    }

    /// Whether a window is named as an image window in its own connection's record.
    pub fn names_image(&self, client: ConnectionId, wid: WindowId) -> bool {
        wid != WindowId::NONE
            && self.records.get(&client).is_some_and(|record| {
                record.image_window == wid || record.inactive_image_window == wid
            })
    }
}

/// The bar's rectangle on a desktop of this size.
pub(crate) fn bar_rect(width: u32, height: u32) -> DesktopRect {
    DesktopRect::new(0, 0, width, MENU_BAR_HEIGHT.min(height))
}
