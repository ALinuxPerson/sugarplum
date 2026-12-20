use sugarplum_models::{OrderPlace, WindowId, WindowLevel};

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

    /// The windows that are mapped and have a frame, or are fading out when `fading`, and are not
    /// status items squeezed out of the bar, in stacking order.
    fn candidates<'a>(
        &'a self,
        windows: &'a Windows,
        fading: bool,
    ) -> impl DoubleEndedIterator<Item = &'a Window> + Clone {
        self.order
            .iter()
            .filter_map(|&key| windows.get(key))
            .filter(move |win| {
                (win.mapped || (fading && win.is_fading())) && win.presented && !win.status_hidden
            })
    }

    /// The windows on screen, bottom first: those below the Dock's level, the Dock, then everything
    /// above its level. The server's menu bar is drawn and takes presses between the last two.
    pub fn visible<'a>(
        &'a self,
        windows: &'a Windows,
    ) -> impl DoubleEndedIterator<Item = &'a Window> {
        self.below_bar(windows, false)
            .chain(self.above_bar(windows, false))
    }

    fn below_bar<'a>(
        &'a self,
        windows: &'a Windows,
        fading: bool,
    ) -> impl DoubleEndedIterator<Item = &'a Window> {
        let drawn = self.candidates(windows, fading);
        drawn
            .clone()
            .filter(|win| win.level < WindowLevel::Dock)
            .chain(drawn.filter(|win| win.level == WindowLevel::Dock))
    }

    fn above_bar<'a>(
        &'a self,
        windows: &'a Windows,
        fading: bool,
    ) -> impl DoubleEndedIterator<Item = &'a Window> {
        self.candidates(windows, fading)
            .filter(|win| win.level > WindowLevel::Dock)
    }

    /// Every window, front to back, with its tier: what [`Stacking::visible`] draws (above the Dock's
    /// level, the Dock, below it), reversed, then the windows that are not on screen from the top of the
    /// stack down, then those never stacked.
    pub fn listing<'a>(&'a self, windows: &'a Windows) -> Vec<(&'a Window, &'static str)> {
        let tier = |win: &Window| match win.level.cmp(&WindowLevel::Dock) {
            std::cmp::Ordering::Less => "below_dock",
            std::cmp::Ordering::Equal => "dock",
            std::cmp::Ordering::Greater => "above_dock",
        };
        let mut seen: Vec<WindowKey> = Vec::new();
        let mut list = Vec::new();
        for win in self.visible(windows).rev() {
            seen.push(win.key());
            list.push((win, tier(win)));
        }
        for win in self
            .order
            .iter()
            .rev()
            .filter_map(|&key| windows.get(key))
            .chain(windows.iter())
        {
            if !seen.contains(&win.key()) {
                seen.push(win.key());
                list.push((win, "off_screen"));
            }
        }
        list
    }

    /// The windows to draw below the menu bar, bottom first, with those fading out: those below the
    /// Dock's level, then the Dock.
    pub fn drawn_below_menu_bar<'a>(
        &'a self,
        windows: &'a Windows,
    ) -> impl DoubleEndedIterator<Item = &'a Window> {
        self.below_bar(windows, true)
    }

    /// The windows to draw above the menu bar, bottom first: those above the Dock's level.
    pub fn drawn_above_menu_bar<'a>(
        &'a self,
        windows: &'a Windows,
    ) -> impl DoubleEndedIterator<Item = &'a Window> {
        self.above_bar(windows, true)
    }
}
