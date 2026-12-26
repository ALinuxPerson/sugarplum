//! Movement groups: windows attached to a parent window, which move with it when the server moves the parent itself
//! (`SLSAddWindowToWindowMovementGroup`). They have nothing to do with the [ordering groups](super::groups), and their
//! windows may be of several connections.

use rustc_hash::FxHashMap;
use sugarplum_models::WindowTags;

use crate::WindowKey;
use crate::scene::Scene;

/// Which windows move with which.
#[derive(Default)]
pub(super) struct MovementGroups {
    /// Parent to members in the order they were attached. No list is empty.
    members: FxHashMap<WindowKey, Vec<WindowKey>>,
    /// Member to parent. A window has at most one.
    parent: FxHashMap<WindowKey, WindowKey>,
}

impl MovementGroups {
    /// Attach `member` to `parent`, last, moving it from any other parent. `false`, changing nothing, if it is attached to that
    /// one already, or if they are the same window or `parent` is below `member`: a cycle, which Big Sur's server only
    /// notices in part of its state.
    fn attach(&mut self, parent: WindowKey, member: WindowKey) -> bool {
        let mut above = Some(parent);
        while let Some(key) = above {
            if key == member {
                return false;
            }
            above = self.parent.get(&key).copied();
        }
        if self.parent.get(&member) == Some(&parent) {
            return false;
        }
        self.detach(member);
        self.members.entry(parent).or_default().push(member);
        self.parent.insert(member, parent);
        true
    }

    /// Take a window out of its parent's group. Its own members stay attached to it. Returns the parent it had.
    fn detach(&mut self, member: WindowKey) -> Option<WindowKey> {
        let parent = self.parent.remove(&member)?;
        if let Some(members) = self.members.get_mut(&parent) {
            members.retain(|&other| other != member);
            if members.is_empty() {
                self.members.remove(&parent);
            }
        }
        Some(parent)
    }

    /// Detach every member of a window. Returns them.
    fn clear(&mut self, parent: WindowKey) -> Vec<WindowKey> {
        let members = self.members.remove(&parent).unwrap_or_default();
        for member in &members {
            self.parent.remove(member);
        }
        members
    }

    /// Forget a window that is gone. Its members are attached to its parent instead. Returns those that have no parent now,
    /// because it had none.
    fn forget_window(&mut self, key: WindowKey) -> Vec<WindowKey> {
        let members = self.clear(key);
        let Some(parent) = self.detach(key) else {
            return members;
        };
        for member in members {
            self.attach(parent, member);
        }
        Vec::new()
    }

    /// The windows attached directly to `key`, in the order they were attached.
    fn members(&self, key: WindowKey) -> &[WindowKey] {
        self.members.get(&key).map_or(&[], Vec::as_slice)
    }
}

impl Scene {
    /// Attach a window to another, instead of the one that it moves with now, if any. `false`, changing nothing, if one of
    /// them does not exist, if it is attached to that one already, or if `parent` is `member` or below it.
    pub fn join_movement_group(&mut self, parent: WindowKey, member: WindowKey) -> bool {
        if !self.contains(parent) || !self.contains(member) {
            return false;
        }
        let first = !self.movement.parent.contains_key(&member);
        let attached = self.movement.attach(parent, member);
        if attached
            && first
            && let Some(win) = self.windows.get_mut(member)
        {
            win.tags.insert(WindowTags::MOVES_WITH_PARENT);
        }
        attached
    }

    /// Detach a window from `parent`. `false`, changing nothing, if it is not attached to that one.
    pub fn leave_movement_group(&mut self, parent: WindowKey, member: WindowKey) -> bool {
        if !self.movement_group(parent).contains(&member) {
            return false;
        }
        self.movement.detach(member);
        self.untag(&[member]);
        true
    }

    /// Detach every window that is attached to this one. Returns how many there were.
    pub fn clear_movement_group(&mut self, parent: WindowKey) -> usize {
        let detached = self.movement.clear(parent);
        self.untag(&detached);
        detached.len()
    }

    /// The windows attached to this one itself, in the order they were attached.
    pub fn movement_group(&self, key: WindowKey) -> &[WindowKey] {
        self.movement.members(key)
    }

    /// Every window that moves with this one, at any depth, without those that `stays` names and what is attached below them.
    pub fn moving_with(&self, key: WindowKey, stays: impl Fn(WindowKey) -> bool) -> Vec<WindowKey> {
        let mut found = vec![key];
        let mut asked = 0;
        while let Some(&parent) = found.get(asked) {
            let members = self.movement_group(parent).iter().copied();
            found.extend(members.filter(|&member| !stays(member)));
            asked += 1;
        }
        found.split_off(1)
    }

    /// Take a window that is gone out of the movement groups.
    pub(super) fn forget_movement(&mut self, key: WindowKey) {
        let orphans = self.movement.forget_window(key);
        self.untag(&orphans);
    }

    /// Take the tag of a window with a parent from windows that have none now.
    fn untag(&mut self, windows: &[WindowKey]) {
        for &key in windows {
            if let Some(win) = self.windows.get_mut(key) {
                win.tags.remove(WindowTags::MOVES_WITH_PARENT);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::{OWNER, shown};
    use sugarplum_models::ConnectionId;

    fn tagged(scene: &Scene, key: WindowKey) -> bool {
        let win = scene.get(key).expect("a window");
        win.tags().contains(WindowTags::MOVES_WITH_PARENT)
    }

    fn windows<const N: usize>() -> (Scene, [WindowKey; N]) {
        let mut scene = Scene::default();
        let keys = [(); N].map(|()| shown(&mut scene, OWNER));
        (scene, keys)
    }

    #[test]
    fn a_window_has_one_parent_and_a_tag_while_it_has_one() {
        let (mut scene, [a, b, c, d]) = windows();
        assert!(scene.join_movement_group(a, c));
        assert!(scene.join_movement_group(a, d));
        assert_eq!(scene.movement_group(a), [c, d]);
        assert!(tagged(&scene, c) && !tagged(&scene, a));
        // The parent it has already: it keeps its place in the list.
        assert!(!scene.join_movement_group(a, c));
        assert_eq!(scene.movement_group(a), [c, d]);
        assert!(scene.join_movement_group(b, c));
        assert_eq!(scene.movement_group(a), [d]);
        assert_eq!(scene.movement_group(b), [c]);
        assert!(tagged(&scene, c));
        // Only its own parent lets it go.
        assert!(!scene.leave_movement_group(a, c));
        assert!(tagged(&scene, c));
        assert!(scene.leave_movement_group(b, c));
        assert!(!scene.leave_movement_group(b, c));
        assert!(!tagged(&scene, c));
        assert_eq!(scene.movement_group(b), []);
    }

    #[test]
    fn a_window_is_not_attached_below_itself_or_to_one_that_does_not_exist() {
        let (mut scene, [a, b, c]) = windows();
        assert!(scene.join_movement_group(a, b));
        assert!(scene.join_movement_group(b, c));
        for (parent, member) in [(a, a), (b, a), (c, a)] {
            assert!(!scene.join_movement_group(parent, member));
        }
        let none = (a.0, sugarplum_models::WindowId(1));
        assert!(!scene.join_movement_group(none, a));
        assert!(!scene.join_movement_group(a, none));
        assert!(!tagged(&scene, a));
        assert_eq!(scene.movement_group(a), [b]);
        assert_eq!(scene.movement_group(none), []);
    }

    #[test]
    fn clearing_a_group_detaches_its_own_members_and_not_theirs() {
        let (mut scene, [a, b, c, d]) = windows();
        for (parent, member) in [(a, b), (a, c), (c, d)] {
            assert!(scene.join_movement_group(parent, member));
        }
        assert_eq!(scene.clear_movement_group(a), 2);
        assert_eq!(scene.clear_movement_group(a), 0);
        assert_eq!(
            [b, c, d].map(|key| tagged(&scene, key)),
            [false, false, true]
        );
        assert_eq!(scene.movement_group(c), [d]);
        // They can be attached again, the other way round.
        assert!(scene.join_movement_group(b, a));
    }

    #[test]
    fn the_members_of_a_window_that_goes_are_attached_to_its_parent() {
        let (mut scene, [a, b, c, d, e]) = windows();
        for (parent, member) in [(a, b), (b, c), (b, d), (a, e)] {
            assert!(scene.join_movement_group(parent, member));
        }
        assert!(scene.remove(b).is_some());
        assert_eq!(scene.movement_group(a), [e, c, d]);
        assert!(tagged(&scene, c) && tagged(&scene, d));
        // Without a parent of its own they have none from then on.
        assert!(scene.remove(a).is_some());
        for key in [c, d, e] {
            assert!(!tagged(&scene, key));
            assert_eq!(scene.movement_group(key), []);
        }
        assert!(scene.join_movement_group(c, d));
        assert!(scene.movement.members.len() == 1 && scene.movement.parent.len() == 1);
    }

    #[test]
    fn the_windows_of_a_connection_that_closes_leave_the_groups_of_others() {
        let mut scene = Scene::default();
        let other = ConnectionId(2);
        let [root, first, second] = [other, OWNER, OWNER].map(|owner| shown(&mut scene, owner));
        let member = shown(&mut scene, other);
        // Two windows of the connection between the ones that stay.
        for (parent, member) in [(root, first), (first, second), (second, member)] {
            assert!(scene.join_movement_group(parent, member));
        }
        assert_eq!(scene.remove_owned_by(OWNER).len(), 2);
        assert_eq!(scene.movement_group(root), [member]);
        assert!(tagged(&scene, member));
        assert_eq!(scene.remove_owned_by(other).len(), 2);
        assert!(scene.movement.members.is_empty() && scene.movement.parent.is_empty());
    }

    #[test]
    fn what_moves_with_a_window_is_found_at_any_depth_except_below_one_that_stays() {
        let (mut scene, [a, b, c, d, e]) = windows();
        for (parent, member) in [(a, b), (a, c), (b, d), (d, e)] {
            assert!(scene.join_movement_group(parent, member));
        }
        assert_eq!(scene.moving_with(a, |_| false), [b, c, d, e]);
        assert_eq!(scene.moving_with(a, |key| key == b), [c]);
        assert_eq!(scene.moving_with(d, |_| false), [e]);
        assert_eq!(scene.moving_with(e, |_| false), []);
    }
}
