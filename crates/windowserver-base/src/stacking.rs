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

    /// Move a window to where `place` says. Without a relative window (`relative_to` of
    /// [`WindowId::NONE`], or one that is not stacked) Big Sur raises to the top of the window's level
    /// for [`OrderPlace::Above`] and [`OrderPlace::Front`], and sends it to the bottom of its level for
    /// [`OrderPlace::Below`]. With one, [`OrderPlace::Above`] and [`OrderPlace::Below`] put it directly
    /// above or below that window, and [`OrderPlace::Front`] ignores it.
    pub fn place(
        &mut self,
        key: WindowKey,
        place: OrderPlace,
        relative_to: WindowId,
        windows: &Windows,
    ) {
        if place == OrderPlace::Out {
            // An ordered-out window is not drawn, so its place only matters while it fades.
            self.order.retain(|&item| item != key);
            let index = self
                .relative_index(key, relative_to)
                .unwrap_or(self.order.len());
            self.order.insert(index, key);
            return;
        }
        if windows.get(key).is_none() {
            self.order.retain(|&item| item != key);
            self.order.push(key);
            return;
        }
        self.order.retain(|&item| item != key);
        let relative = match place {
            OrderPlace::Front => None,
            _ => self.relative_index(key, relative_to),
        };
        match (place, relative) {
            (OrderPlace::Above, Some(index)) => self.order.insert(index + 1, key),
            (OrderPlace::Below, Some(index)) => self.order.insert(index, key),
            (OrderPlace::Below, None) => self.lower_in_level(key, windows),
            _ => self.raise_in_level(key, windows),
        }
    }

    /// Where the window numbered `relative_to` is, if it is stacked and is not `key`. Window numbers
    /// are global, and a window can be ordered against another connection's.
    fn relative_index(&self, key: WindowKey, relative_to: WindowId) -> Option<usize> {
        (relative_to != WindowId::NONE && relative_to != key.1).then_some(())?;
        self.order.iter().position(|&(_, wid)| wid == relative_to)
    }

    /// Send a window to the bottom of its own level: right before the first other window whose level
    /// is not lower, or to the top if there is none.
    pub fn lower_in_level(&mut self, key: WindowKey, windows: &Windows) {
        let Some(level) = windows.get(key).map(|win| win.level) else {
            return;
        };
        self.order.retain(|&item| item != key);
        let index = self
            .order
            .iter()
            .position(|&item| windows.get(item).is_some_and(|win| win.level >= level))
            .unwrap_or(self.order.len());
        self.order.insert(index, key);
    }

    /// The topmost of these windows in the stack, if any is stacked.
    pub fn highest(&self, keys: &[WindowKey]) -> Option<WindowKey> {
        self.order
            .iter()
            .rev()
            .copied()
            .find(|key| keys.contains(key))
    }

    /// The lowest of these windows in the stack, if any is stacked.
    pub fn lowest(&self, keys: &[WindowKey]) -> Option<WindowKey> {
        self.order.iter().copied().find(|key| keys.contains(key))
    }

    /// Move a window to the top of its own level: right after the last other window whose level is
    /// not higher, or to the bottom if there is none. Windows of higher levels keep their place.
    pub fn raise_in_level(&mut self, key: WindowKey, windows: &Windows) {
        let Some(level) = windows.get(key).map(|win| win.level) else {
            return;
        };
        self.order.retain(|&item| item != key);
        let index = self
            .order
            .iter()
            .rposition(|&item| windows.get(item).is_some_and(|win| win.level <= level))
            .map_or(0, |index| index + 1);
        self.order.insert(index, key);
    }

    /// Raise the windows that `wanted` selects, each to the top of its level, keeping their order.
    /// Returns how many there were.
    pub fn raise_each_in_level(
        &mut self,
        windows: &Windows,
        wanted: impl Fn(WindowKey) -> bool,
    ) -> usize {
        let raised: Vec<WindowKey> = self
            .order
            .iter()
            .copied()
            .filter(|&key| wanted(key))
            .collect();
        for &key in &raised {
            self.raise_in_level(key, windows);
        }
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

    /// Every window, front to back: those above the Dock's level, the Dock, then those below it, each from the top of the
    /// stack down and then those never stacked. Unlike [`Stacking::listing`] it takes no account of whether a window is on
    /// screen, so one that is ordered in has its place before its first frame.
    pub fn front_to_back<'a>(&'a self, windows: &'a Windows) -> Vec<&'a Window> {
        let mut list: Vec<&Window> = self
            .order
            .iter()
            .rev()
            .filter_map(|&key| windows.get(key))
            .chain(
                windows
                    .iter()
                    .filter(|win| !self.order.contains(&win.key())),
            )
            .collect();
        // Stable: within a tier the order stays.
        list.sort_by_key(|win| std::cmp::Reverse(win.level.cmp(&WindowLevel::Dock)));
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

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::Pid;

    fn setup(levels: &[WindowLevel]) -> (Stacking, Windows, Vec<WindowKey>) {
        let mut stacking = Stacking::default();
        let mut windows = Windows::default();
        let keys: Vec<WindowKey> = (1..)
            .zip(levels)
            .map(|(n, _)| (Pid(1), WindowId(n)))
            .collect();
        for (&key, &level) in keys.iter().zip(levels) {
            windows.entry(key).level = level;
            stacking.push(key);
        }
        (stacking, windows, keys)
    }

    #[test]
    fn raising_stops_at_the_top_of_the_windows_own_level() {
        use WindowLevel::{DesktopIcon, Floating, Normal};
        // Bottom first: desktop, normal, floating, desktop, normal.
        let (mut stacking, windows, k) =
            setup(&[DesktopIcon, Normal, Floating, DesktopIcon, Normal]);
        stacking.raise_in_level(k[0], &windows);
        // After the last window of a level at or below its own: the second desktop window.
        assert_eq!(stacking.order, [k[1], k[2], k[3], k[0], k[4]]);
        stacking.raise_in_level(k[1], &windows);
        assert_eq!(stacking.order, [k[2], k[3], k[0], k[4], k[1]]);
        // A window that is the only one of its level and lowest goes to the bottom side.
        stacking.raise_in_level(k[2], &windows);
        assert_eq!(stacking.order, [k[3], k[0], k[4], k[1], k[2]]);
    }

    #[test]
    fn front_to_back_keeps_each_tiers_stack_and_ends_it_with_the_windows_never_stacked() {
        use WindowLevel::{Dock, Floating, Normal, PopUpMenu};
        // Bottom first, out of tier order; none has a frame.
        let (stacking, mut windows, k) =
            setup(&[PopUpMenu, Normal, Dock, Floating, PopUpMenu, Dock]);
        let (above, below) = ((Pid(1), WindowId(20)), (Pid(1), WindowId(21)));
        windows.entry(above).level = PopUpMenu;
        windows.entry(below).level = Normal;
        let keys: Vec<WindowKey> = stacking
            .front_to_back(&windows)
            .into_iter()
            .map(Window::key)
            .collect();
        assert_eq!(keys, [k[4], k[0], above, k[5], k[2], k[3], k[1], below]);
    }

    #[test]
    fn raising_the_lowest_window_with_nothing_at_or_below_goes_first() {
        use WindowLevel::{Floating, Normal};
        let (mut stacking, windows, k) = setup(&[Floating, Normal]);
        stacking.raise_in_level(k[1], &windows);
        assert_eq!(stacking.order, [k[1], k[0]]);
    }

    #[test]
    fn raising_each_keeps_relative_order() {
        use WindowLevel::{DesktopIcon, Normal};
        let (mut stacking, windows, k) = setup(&[Normal, DesktopIcon, Normal, Normal]);
        let wanted = [k[0], k[1], k[2]];
        assert_eq!(
            stacking.raise_each_in_level(&windows, |key| wanted.contains(&key)),
            3
        );
        assert_eq!(stacking.order, [k[1], k[3], k[0], k[2]]);
    }
}
