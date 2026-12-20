use sugarplum_models::{OrderPlace, Pid, WindowId, WindowLevel};

use crate::window::Windows;
use crate::{Window, WindowKey};

/// Which window is above which.
#[derive(Default)]
pub(crate) struct Stacking {
    /// Bottom first, within each tier that [`Stacking::visible`] draws.
    order: Vec<WindowKey>,
    /// Menu-bar status items in registration order, which is right to left and
    /// independent of stacking and per-process window numbers.
    pub status: Vec<WindowKey>,
}

impl Stacking {
    /// Put a window on top, unless it is already stacked.
    pub fn push(&mut self, key: WindowKey) {
        if !self.order.contains(&key) {
            self.order.push(key);
        }
    }

    /// Move a window to where `place` says, relative to the window numbered
    /// `relative_to` if it is stacked.
    pub fn place(&mut self, key: WindowKey, place: OrderPlace, relative_to: WindowId) {
        self.order.retain(|&item| item != key);
        let relative = self.order.iter().position(|&(_, wid)| wid == relative_to);
        let index = match (place, relative) {
            (OrderPlace::Front, _) => self.order.len(),
            (OrderPlace::Above, Some(index)) => index + 1,
            (_, Some(index)) => index,
            (OrderPlace::Below, None) => 0,
            _ => self.order.len(),
        };
        self.order.insert(index, key);
    }

    /// Move the windows that `wanted` selects to the top, keeping their order.
    /// Returns how many there were.
    pub fn raise(&mut self, wanted: impl Fn(WindowKey) -> bool) -> usize {
        let raised: Vec<WindowKey> = self
            .order
            .iter()
            .copied()
            .filter(|&key| wanted(key))
            .collect();
        self.order.retain(|key| !raised.contains(key));
        self.order.extend(&raised);
        raised.len()
    }

    pub fn remove(&mut self, key: WindowKey) {
        self.order.retain(|&item| item != key);
    }

    /// Forget windows that no longer exist.
    pub fn retain(&mut self, windows: &Windows) {
        self.order.retain(|&key| windows.contains(key));
        self.status.retain(|&key| windows.contains(key));
    }

    /// The windows on screen, bottom first: ordinary windows, the Dock, the
    /// active app's menu bar, then everything above the Dock's level.
    pub fn visible<'a>(
        &'a self,
        windows: &'a Windows,
        active: Option<Pid>,
    ) -> impl DoubleEndedIterator<Item = &'a Window> {
        self.tiers(windows, active, false)
    }

    /// The windows to draw: the visible ones and those fading out, which are no longer on screen
    /// for any other purpose.
    pub fn drawn<'a>(
        &'a self,
        windows: &'a Windows,
        active: Option<Pid>,
    ) -> impl DoubleEndedIterator<Item = &'a Window> {
        self.tiers(windows, active, true)
    }

    fn tiers<'a>(
        &'a self,
        windows: &'a Windows,
        active: Option<Pid>,
        fading: bool,
    ) -> impl DoubleEndedIterator<Item = &'a Window> {
        let visible = self
            .order
            .iter()
            .filter_map(|&key| windows.get(key))
            .filter(move |win| {
                (win.mapped || (fading && win.is_fading()))
                    && win.presented
                    && (!win.is_menubar() || Some(win.pid()) == active)
            });
        visible
            .clone()
            .filter(|win| !win.is_menubar() && win.level < WindowLevel::Dock)
            .chain(
                visible
                    .clone()
                    .filter(|win| !win.is_menubar() && win.level == WindowLevel::Dock),
            )
            .chain(visible.clone().filter(|win| win.is_menubar()))
            .chain(visible.filter(|win| !win.is_menubar() && win.level > WindowLevel::Dock))
    }
}
