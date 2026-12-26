//! Which window is in front: by its level, its place in the stack and its ordering group.

use std::cmp::Ordering;

use sugarplum_models::{GroupOrdering, OrderPlace, Pid, WindowId, WindowLevel};

use crate::WindowKey;
use crate::scene::Scene;

impl Scene {
    /// Order a window alone: in, at a place among the others of its level, or out. Returns whether there is such a window.
    pub fn order(&mut self, key: WindowKey, place: OrderPlace, relative_to: WindowId) -> bool {
        let Some(win) = self.windows.get_mut(key) else {
            return false;
        };
        // An order-out with the fade property set keeps the window drawn, fading, though it is
        // ordered out in every other way; a second order-out or an order-in ends the fade at once.
        // A fade to another opacity goes on while the window stays on screen.
        let was_fading = win.is_fading();
        let fades = place == OrderPlace::Out && !was_fading && win.start_fade();
        if !fades && (was_fading || place == OrderPlace::Out) {
            win.end_fade();
        }
        win.ordered = place != OrderPlace::Out;
        if fades {
            tracing::debug!(
                pid = key.0.0,
                wid = key.1.0,
                duration_ms = win.fade_duration.as_millis() as u64,
                "fade started"
            );
        } else if was_fading {
            tracing::debug!(pid = key.0.0, wid = key.1.0, "fade cut short");
        }
        self.stacking.place(key, place, relative_to, &self.windows);
        let (pid, wid) = key;
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            place = i32::from(place),
            "window ordered"
        );
        true
    }

    /// Put the windows attached under `parent` against it, and theirs against them: each that is ordered in goes directly
    /// above or below its parent, keeping group order, and one that is ordered out stays out. An attached window of another
    /// level stays in it, at the end nearest to its parent.
    pub fn place_attached(&mut self, parent: WindowKey) {
        // The parent and what was placed on each side of it so far.
        let (mut above, mut below) = (vec![parent], vec![parent]);
        for (child, ordering) in self.groups.children(parent).to_vec() {
            let Some(child_win) = self.windows.get(child).filter(|win| win.ordered) else {
                continue;
            };
            let level = child_win.level;
            // The child goes beyond what was placed on its side, but not beyond a window whose level is
            // further out than its own: that would send it to the end of its level, away from the parent.
            let reachable = |placed: &[WindowKey], further: Ordering| -> Vec<WindowKey> {
                let within = |key: &WindowKey| {
                    self.windows
                        .get(*key)
                        .is_some_and(|win| win.ordered && win.level.cmp(&level) != further)
                };
                placed.iter().copied().filter(within).collect()
            };
            let (place, anchor, side) = match ordering {
                GroupOrdering::Above => (
                    OrderPlace::Above,
                    self.stacking.highest(&reachable(&above, Ordering::Greater)),
                    &mut above,
                ),
                GroupOrdering::Below => (
                    OrderPlace::Below,
                    self.stacking.lowest(&reachable(&below, Ordering::Less)),
                    &mut below,
                ),
            };
            side.push(child);
            side.extend(self.groups.descendants(child));
            self.order(child, place, anchor.unwrap_or(parent).1);
            self.place_attached(child);
        }
    }

    /// Move a window to the top of its level.
    pub fn raise(&mut self, key: WindowKey) {
        if self.windows.contains(key) {
            self.stacking.raise_in_level(key, &self.windows);
        }
    }

    /// Raise the windows of a process that are ordered in and can take the keyboard, each to the top of its level, keeping
    /// their order. Returns how many there were.
    pub fn raise_all_of(&mut self, pid: Pid) -> usize {
        let windows = &self.windows;
        self.stacking.raise_each_in_level(windows, |key| {
            key.0 == pid
                && windows
                    .get(key)
                    .is_some_and(|win| win.ordered && win.is_focusable())
        })
    }

    /// Set a window's own level, which is not the one it is stacked at if it has a [system level](Self::set_system_level).
    pub fn set_own_level(&mut self, key: WindowKey, level: WindowLevel) {
        // A system level stays in place of the new one.
        match self.windows.get_mut(key).map(|win| &mut win.own_level) {
            Some(Some(own)) => *own = level,
            _ => self.change_level(key, level),
        }
    }

    /// Give a window a system level, which counts instead of its own level from now on.
    /// [`Window::own_level`](crate::Window::own_level) stays what it was.
    pub fn set_system_level(&mut self, key: WindowKey, level: WindowLevel) {
        if let Some(win) = self.windows.get_mut(key) {
            win.own_level.get_or_insert(win.level);
            self.change_level(key, level);
        }
    }

    /// Give a window a level. Every change of a level ends here, because the stack is sorted by level.
    /// As on Big Sur, the level it already has moves nothing, and a new one takes the window to its top.
    /// If windows of its ordering group that are ordered in and at the new level belong above it, all of
    /// the group's windows there go to the top together, in group order. Those at other levels stay where
    /// they are.
    pub fn change_level(&mut self, key: WindowKey, level: WindowLevel) {
        let Some(win) = self.windows.get_mut(key).filter(|win| win.level != level) else {
            return;
        };
        win.level = level;
        let ordered = win.ordered;
        self.stacking.level_changed(key, &self.windows);
        if !ordered {
            return;
        }
        let mut group = self.groups.bottom_to_top(key);
        group.retain(|&member| {
            self.windows
                .get(member)
                .is_some_and(|win| win.ordered && win.level == level)
        });
        if group.last() != Some(&key) {
            for member in group {
                self.stacking.raise_in_level(member, &self.windows);
            }
        }
    }

    /// Attach a window to another of the same connection, instead of the one it is attached to. `false`, changing nothing, if
    /// there is no such window, or if `parent` is `child` or attached under it.
    pub fn attach(&mut self, parent: WindowKey, child: WindowKey, ordering: GroupOrdering) -> bool {
        let owner = |key| self.windows.get(key).map(|win| win.owner);
        let same_owner = owner(child).is_some_and(|child| owner(parent) == Some(child));
        same_owner && self.groups.attach(parent, child, ordering)
    }

    /// Detach a window from the one it is attached to. Those attached to it stay with it.
    pub fn detach(&mut self, key: WindowKey) {
        self.groups.detach_from_parent(key);
    }

    /// Detach a window from the one it is attached to, and those attached to it from it.
    pub fn leave_group(&mut self, key: WindowKey) {
        self.groups.detach_all(key);
    }

    /// Every window attached under this one, parents before their children, in group order.
    pub fn descendants(&self, key: WindowKey) -> Vec<WindowKey> {
        self.groups.descendants(key)
    }

    /// The windows that are ordered together with this one, itself included, bottom to top. Only itself if it is in no group.
    pub fn group(&self, key: WindowKey) -> Vec<WindowKey> {
        self.groups.bottom_to_top(key)
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::ConnectionId;

    use super::*;
    use crate::scene::tests::{OWNER, shown, stack};

    /// A window at each of these levels, all on screen.
    fn windows_at<const N: usize>(levels: [WindowLevel; N]) -> (Scene, [WindowKey; N]) {
        let mut scene = Scene::default();
        let keys = levels.map(|level| {
            let key = shown(&mut scene, OWNER);
            scene.set_own_level(key, level);
            key
        });
        (scene, keys)
    }

    #[test]
    fn the_stack_is_sorted_by_level_whichever_way_a_level_changes() {
        use WindowLevel::{Floating, Normal, PopUpMenu};
        type Change = fn(&mut Scene, WindowKey, WindowLevel);
        let ways: [Change; 3] = [
            Scene::set_own_level,
            Scene::set_system_level,
            Scene::change_level,
        ];
        for change in ways {
            let (mut scene, [a, b, c, d]) = windows_at([Normal, Normal, Floating, PopUpMenu]);
            // Up to the top of a level that has a window, and down again.
            change(&mut scene, a, Floating);
            assert_eq!(stack(&scene), [b, c, a, d]);
            change(&mut scene, d, Normal);
            assert_eq!(stack(&scene), [b, d, c, a]);
            // The level it has moves nothing.
            change(&mut scene, b, Normal);
            assert_eq!(stack(&scene), [b, d, c, a]);
            assert!(scene.visible().is_sorted_by_key(|win| win.level()));
        }
    }

    #[test]
    fn an_own_level_does_not_count_while_there_is_a_system_level() {
        use WindowLevel::{DesktopIcon, Floating, Normal, PopUpMenu};
        let (mut scene, [a, b]) = windows_at([Normal, Floating]);
        scene.set_system_level(a, PopUpMenu);
        let levels = |scene: &Scene| scene.get(a).map(|win| (win.level(), win.own_level()));
        assert_eq!(levels(&scene), Some((PopUpMenu, Normal)));
        scene.set_own_level(a, DesktopIcon);
        assert_eq!(levels(&scene), Some((PopUpMenu, DesktopIcon)));
        assert_eq!(stack(&scene), [b, a]);
        // Another system level leaves the own one alone.
        scene.set_system_level(a, Normal);
        assert_eq!(levels(&scene), Some((Normal, DesktopIcon)));
        assert_eq!(stack(&scene), [a, b]);
    }

    #[test]
    fn ordering_and_raising_a_window_keep_it_in_its_level() {
        use WindowLevel::{Floating, Normal};
        let (mut scene, [a, b, c]) = windows_at([Normal, Normal, Floating]);
        assert!(scene.order(a, OrderPlace::Above, c.1));
        assert_eq!(stack(&scene), [b, a, c]);
        scene.raise(b);
        assert_eq!(stack(&scene), [a, b, c]);
        assert!(scene.order(c, OrderPlace::Below, a.1));
        assert_eq!(stack(&scene), [a, b, c]);
    }

    #[test]
    fn a_window_that_does_not_exist_is_neither_ordered_nor_raised_nor_attached() {
        let (mut scene, [a]) = windows_at([WindowLevel::Normal]);
        let none = (a.0, WindowId(1));
        assert!(!scene.order(none, OrderPlace::Above, WindowId::NONE));
        scene.raise(none);
        assert_eq!(scene.stacking.highest(&[none]), None);
        assert!(!scene.attach(none, a, GroupOrdering::Above));
        assert!(!scene.attach(a, none, GroupOrdering::Above));
        assert_eq!(scene.group(a), [a]);
    }

    #[test]
    fn only_windows_of_one_connection_are_attached() {
        let mut scene = Scene::default();
        let [parent, child] = [(); 2].map(|()| shown(&mut scene, OWNER));
        let other = shown(&mut scene, ConnectionId(2));
        assert!(!scene.attach(parent, other, GroupOrdering::Above));
        assert!(scene.attach(parent, child, GroupOrdering::Above));
        assert_eq!(scene.group(child), [parent, child]);
        scene.detach(child);
        assert_eq!(scene.group(child), [child]);
    }
}
