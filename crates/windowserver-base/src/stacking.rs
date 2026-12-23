use sugarplum_models::{OrderPlace, WindowId, WindowLevel};

use crate::window::Windows;
use crate::{Window, WindowKey};

/// Which window is above which.
#[derive(Default)]
pub(crate) struct Stacking {
    /// Every stacked window, bottom first and always sorted by level, as on Big Sur. A window may only
    /// go in through [`Stacking::insert`] at an index within its own level ([`Stacking::own_level`]),
    /// and a stacked window whose level changes must be moved ([`Stacking::level_changed`]).
    order: Vec<WindowKey>,
    /// Menu-bar status items in registration order, which is right to left and
    /// independent of stacking and per-process window numbers.
    pub status: Vec<WindowKey>,
}

impl Stacking {
    /// The level a window is stacked at: the default one until it is recorded.
    fn level(key: WindowKey, windows: &Windows) -> WindowLevel {
        windows
            .get(key)
            .map_or_else(WindowLevel::default, |win| win.level)
    }

    /// The lowest and the highest index at which `key` can go in and be in its own level. `key` itself
    /// must not be in the stack.
    fn own_level(&self, key: WindowKey, windows: &Windows) -> (usize, usize) {
        let level = Self::level(key, windows);
        (
            self.order
                .partition_point(|&item| Self::level(item, windows) < level),
            self.order
                .partition_point(|&item| Self::level(item, windows) <= level),
        )
    }

    fn insert(&mut self, index: usize, key: WindowKey, windows: &Windows) {
        self.order.insert(index, key);
        debug_assert!(
            self.order
                .is_sorted_by_key(|&item| Self::level(item, windows)),
            "the stack is not sorted by level"
        );
    }

    /// Put a window on top of its level, unless it is already stacked. One that is not recorded yet
    /// goes to the top of the default level, which it will have.
    pub fn push(&mut self, key: WindowKey, windows: &Windows) {
        if !self.order.contains(&key) {
            self.raise_in_level(key, windows);
        }
    }

    /// Move a window whose level changed to the top of its new level, whether it went up or down. One
    /// that is not stacked stays so. What this means for its ordering group is up to the caller.
    pub fn level_changed(&mut self, key: WindowKey, windows: &Windows) {
        if self.order.contains(&key) {
            self.raise_in_level(key, windows);
        }
    }

    /// Move a window to where `place` says, always within its own level. Without a relative window
    /// (`relative_to` of [`WindowId::NONE`], or one that is not stacked) Big Sur raises to the top of the
    /// window's level for [`OrderPlace::Above`] and [`OrderPlace::Front`], and sends it to the bottom of
    /// its level for [`OrderPlace::Below`]. With one, [`OrderPlace::Above`] and [`OrderPlace::Below`] put
    /// it directly above or below that window, and [`OrderPlace::Front`] ignores it. If the relative
    /// window is at a higher level, both put it at the top of its own level, and if at a lower one, at
    /// the bottom.
    pub fn place(
        &mut self,
        key: WindowKey,
        place: OrderPlace,
        relative_to: WindowId,
        windows: &Windows,
    ) {
        self.order.retain(|&item| item != key);
        let (bottom, top) = self.own_level(key, windows);
        let index = match (place, self.relative_index(key, relative_to)) {
            (OrderPlace::Above, Some(index)) => index + 1,
            // An ordered-out window is not drawn, so its place only matters while it fades.
            (OrderPlace::Below | OrderPlace::Out, Some(index)) => index,
            (OrderPlace::Below, None) => bottom,
            (OrderPlace::Front, _) | (OrderPlace::Above | OrderPlace::Out, None) => top,
        };
        self.insert(index.clamp(bottom, top), key, windows);
    }

    /// Where the window numbered `relative_to` is, if it is stacked and is not `key`. Window numbers
    /// are global, and a window can be ordered against another connection's.
    fn relative_index(&self, key: WindowKey, relative_to: WindowId) -> Option<usize> {
        (relative_to != WindowId::NONE && relative_to != key.1).then_some(())?;
        self.order.iter().position(|&(_, wid)| wid == relative_to)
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

    /// Move a window to the top of its own level.
    pub fn raise_in_level(&mut self, key: WindowKey, windows: &Windows) {
        self.order.retain(|&item| item != key);
        let (_, top) = self.own_level(key, windows);
        self.insert(top, key, windows);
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
    ) -> impl DoubleEndedIterator<Item = &'a Window> {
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
        self.candidates(windows, false)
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
        self.candidates(windows, true)
            .filter(|win| win.level <= WindowLevel::Dock)
    }

    /// The windows to draw above the menu bar, bottom first: those above the Dock's level.
    pub fn drawn_above_menu_bar<'a>(
        &'a self,
        windows: &'a Windows,
    ) -> impl DoubleEndedIterator<Item = &'a Window> {
        self.candidates(windows, true)
            .filter(|win| win.level > WindowLevel::Dock)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::Pid;

    /// Windows 1, 2 and so on of these levels, each put on top of its level in turn.
    fn setup(levels: &[WindowLevel]) -> (Stacking, Windows, Vec<WindowKey>) {
        let mut stacking = Stacking::default();
        let mut windows = Windows::default();
        let keys: Vec<WindowKey> = (1..)
            .zip(levels)
            .map(|(n, _)| (Pid(1), WindowId(n)))
            .collect();
        for (&key, &level) in keys.iter().zip(levels) {
            windows.entry(key).level = level;
            stacking.push(key, &windows);
        }
        (stacking, windows, keys)
    }

    /// Change a window's level as the server does.
    fn set_level(
        stacking: &mut Stacking,
        windows: &mut Windows,
        key: WindowKey,
        level: WindowLevel,
    ) {
        windows.entry(key).level = level;
        stacking.level_changed(key, windows);
    }

    #[test]
    fn a_new_window_goes_to_the_top_of_its_level() {
        use WindowLevel::{DesktopIcon, Floating, Normal};
        let (mut stacking, windows, k) = setup(&[Floating, Normal, DesktopIcon, Normal]);
        assert_eq!(stacking.order, [k[2], k[1], k[3], k[0]]);
        // One that is not recorded yet has the default level, under the floating window.
        let new = (Pid(1), WindowId(20));
        stacking.push(new, &windows);
        assert_eq!(stacking.order, [k[2], k[1], k[3], new, k[0]]);
        // A stacked window stays where it is.
        stacking.push(k[1], &windows);
        assert_eq!(stacking.order, [k[2], k[1], k[3], new, k[0]]);
    }

    #[test]
    fn raising_stops_at_the_top_of_the_windows_own_level() {
        use WindowLevel::{DesktopIcon, Floating, Normal};
        let (mut stacking, windows, k) =
            setup(&[DesktopIcon, DesktopIcon, Normal, Normal, Floating]);
        stacking.raise_in_level(k[0], &windows);
        assert_eq!(stacking.order, [k[1], k[0], k[2], k[3], k[4]]);
        stacking.raise_in_level(k[2], &windows);
        assert_eq!(stacking.order, [k[1], k[0], k[3], k[2], k[4]]);
        // The only window of its level stays between the others.
        stacking.raise_in_level(k[4], &windows);
        assert_eq!(stacking.order, [k[1], k[0], k[3], k[2], k[4]]);
    }

    #[test]
    fn a_level_change_moves_a_window_to_the_top_of_its_new_level() {
        use WindowLevel::{BackstopMenu, DesktopIcon, Floating, Normal};
        // Raised and lowered into a level that has windows, and into an empty one between two others.
        for (level, expected) in [
            (Floating, [1, 2, 3, 5, 6, 7, 4]),
            (DesktopIcon, [1, 2, 4, 3, 5, 6, 7]),
            (BackstopMenu, [1, 2, 4, 3, 5, 6, 7]),
        ] {
            let (mut stacking, mut windows, k) = setup(&[
                DesktopIcon,
                DesktopIcon,
                Normal,
                Normal,
                Normal,
                Floating,
                Floating,
            ]);
            set_level(&mut stacking, &mut windows, k[3], level);
            assert_eq!(
                stacking.order.iter().map(|key| key.1.0).collect::<Vec<_>>(),
                expected
            );
        }
    }

    #[test]
    fn a_level_change_does_not_stack_a_window() {
        let (mut stacking, mut windows, k) = setup(&[WindowLevel::Normal]);
        let loose = (Pid(1), WindowId(20));
        set_level(&mut stacking, &mut windows, loose, WindowLevel::Floating);
        assert_eq!(stacking.order, k);
    }

    #[test]
    fn a_relative_window_of_another_level_does_not_take_a_window_out_of_its_own() {
        use OrderPlace::{Above, Below, Out};
        use WindowLevel::{DesktopIcon, Floating, Normal};
        // Window 3 in the middle of its level, ordered against 1 (lower) and 5 (higher).
        for (relative, expected) in [(1, [1, 3, 2, 4, 5]), (5, [1, 2, 4, 3, 5])] {
            for place in [Above, Below, Out] {
                let (mut stacking, windows, _) =
                    setup(&[DesktopIcon, Normal, Normal, Normal, Floating]);
                stacking.place((Pid(1), WindowId(3)), place, WindowId(relative), &windows);
                let order: Vec<u32> = stacking.order.iter().map(|key| key.1.0).collect();
                assert_eq!(order, expected, "{place:?} {relative}");
            }
        }
    }

    #[test]
    fn a_window_ordered_out_stays_in_its_level() {
        use WindowLevel::{Floating, Normal};
        let (mut stacking, windows, k) = setup(&[Normal, Normal, Normal, Floating]);
        // On top of its level without a relative window, and directly below one of its own level.
        stacking.place(k[0], OrderPlace::Out, WindowId::NONE, &windows);
        assert_eq!(stacking.order, [k[1], k[2], k[0], k[3]]);
        stacking.place(k[0], OrderPlace::Out, k[2].1, &windows);
        assert_eq!(stacking.order, [k[1], k[0], k[2], k[3]]);
    }

    #[test]
    fn front_to_back_keeps_each_tiers_stack_and_ends_it_with_the_windows_never_stacked() {
        use WindowLevel::{Dock, Floating, Normal, PopUpMenu};
        // None has a frame.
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
