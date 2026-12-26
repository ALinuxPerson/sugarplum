//! Ordering groups: windows of one connection attached to a parent window, which move with it
//! (`SLSAddWindowToWindowOrderingGroup`). The server owns them, not the client, as it owns the
//! stacking.

use rustc_hash::FxHashMap;
use sugarplum_models::GroupOrdering;

use crate::WindowKey;

/// Which windows are attached to which.
#[derive(Default)]
pub(crate) struct OrderingGroups {
    /// Parent to children in the order they were attached.
    children: FxHashMap<WindowKey, Vec<(WindowKey, GroupOrdering)>>,
    /// Child to parent. A window has at most one.
    parent: FxHashMap<WindowKey, WindowKey>,
}

impl OrderingGroups {
    /// Attach `child` to `parent`, moving it from any other parent. `false`, changing nothing, if
    /// they are the same window or `parent` is `child` or already below it (a cycle).
    pub fn attach(&mut self, parent: WindowKey, child: WindowKey, ordering: GroupOrdering) -> bool {
        if parent == child || self.is_descendant(parent, child) {
            return false;
        }
        self.detach_from_parent(child);
        self.children
            .entry(parent)
            .or_default()
            .push((child, ordering));
        self.parent.insert(child, parent);
        true
    }

    /// Take a window out of its parent's group. Its own children stay attached to it.
    pub fn detach_from_parent(&mut self, key: WindowKey) {
        let Some(parent) = self.parent.remove(&key) else {
            return;
        };
        if let Some(siblings) = self.children.get_mut(&parent) {
            siblings.retain(|&(child, _)| child != key);
            if siblings.is_empty() {
                self.children.remove(&parent);
            }
        }
    }

    /// Detach a window from its parent and its children from it.
    pub fn detach_all(&mut self, key: WindowKey) {
        self.detach_from_parent(key);
        for (child, _) in self.children.remove(&key).unwrap_or_default() {
            self.parent.remove(&child);
        }
    }

    /// The windows attached directly to `key`, in the order they were attached.
    pub fn children(&self, key: WindowKey) -> &[(WindowKey, GroupOrdering)] {
        self.children.get(&key).map_or(&[], Vec::as_slice)
    }

    /// Every window attached under `key`, parents before their children, in group order.
    pub fn descendants(&self, key: WindowKey) -> Vec<WindowKey> {
        let mut found = Vec::new();
        self.collect(key, &mut found);
        found
    }

    fn collect(&self, key: WindowKey, found: &mut Vec<WindowKey>) {
        for &(child, _) in self.children(key) {
            found.push(child);
            self.collect(child, found);
        }
    }

    /// The whole group `key` belongs to, bottom to top, as Big Sur stacks it: windows attached above a
    /// window go over it in the order they were attached, each with its own subtree. One attached below
    /// goes under everything of the group so far, also when its parent is itself attached. Only `key`
    /// if it is in no group.
    pub fn bottom_to_top(&self, key: WindowKey) -> Vec<WindowKey> {
        let mut root = key;
        while let Some(&parent) = self.parent.get(&root) {
            root = parent;
        }
        let mut group = vec![root];
        self.stack_children(root, &mut group);
        group
    }

    /// Put everything attached under `key`, which is in `group`, around it. Returns the topmost window
    /// of what is attached above `key`, or `key`.
    fn stack_children(&self, key: WindowKey, group: &mut Vec<WindowKey>) -> WindowKey {
        let mut top = key;
        for &(child, ordering) in self.children(key) {
            match ordering {
                GroupOrdering::Above => {
                    let over = group
                        .iter()
                        .position(|&member| member == top)
                        .map_or(group.len(), |index| index + 1);
                    group.insert(over, child);
                    top = self.stack_children(child, group);
                }
                GroupOrdering::Below => {
                    group.insert(0, child);
                    self.stack_children(child, group);
                }
            }
        }
        top
    }

    /// Whether `key` is attached somewhere under `ancestor`.
    fn is_descendant(&self, key: WindowKey, ancestor: WindowKey) -> bool {
        let mut current = key;
        while let Some(&parent) = self.parent.get(&current) {
            if parent == ancestor {
                return true;
            }
            current = parent;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::{Pid, WindowId};

    fn key(wid: u32) -> WindowKey {
        (Pid(1), WindowId(wid))
    }

    #[test]
    fn groups_keep_order_move_children_and_refuse_cycles() {
        let mut groups = OrderingGroups::default();
        assert!(groups.attach(key(1), key(2), GroupOrdering::Above));
        assert!(groups.attach(key(2), key(3), GroupOrdering::Above));
        assert!(groups.attach(key(1), key(4), GroupOrdering::Below));
        assert_eq!(groups.descendants(key(1)), [key(2), key(3), key(4)]);
        assert_eq!(groups.children(key(1))[1], (key(4), GroupOrdering::Below));
        // Itself, a child as parent of its parent, and a grandchild as parent of the root.
        assert!(!groups.attach(key(1), key(1), GroupOrdering::Above));
        assert!(!groups.attach(key(2), key(1), GroupOrdering::Above));
        assert!(!groups.attach(key(3), key(1), GroupOrdering::Above));
        assert_eq!(groups.descendants(key(1)).len(), 3);
        // Attaching to a new parent moves the window, with what hangs under it.
        assert!(groups.attach(key(4), key(2), GroupOrdering::Above));
        assert_eq!(groups.descendants(key(1)), [key(4), key(2), key(3)]);
    }

    #[test]
    fn a_group_is_listed_bottom_to_top_from_any_of_its_windows() {
        use GroupOrdering::{Above, Below};
        let listing = |links: &[(u32, u32, GroupOrdering)]| -> Vec<u32> {
            let mut groups = OrderingGroups::default();
            for &(parent, child, ordering) in links {
                assert!(groups.attach(key(parent), key(child), ordering));
            }
            let listing = groups.bottom_to_top(key(1));
            for &member in &listing {
                assert_eq!(groups.bottom_to_top(member), listing);
            }
            listing.iter().map(|member| member.1.0).collect()
        };
        assert_eq!(listing(&[]), [1]);
        // Above in the order they were attached, each with its own subtree.
        assert_eq!(listing(&[(1, 2, Above), (1, 3, Above)]), [1, 2, 3]);
        assert_eq!(
            listing(&[(1, 2, Above), (1, 3, Above), (2, 4, Above)]),
            [1, 2, 4, 3]
        );
        // Below goes under all of the group, whichever window it is attached to.
        assert_eq!(listing(&[(1, 2, Below), (1, 3, Above)]), [2, 1, 3]);
        assert_eq!(listing(&[(1, 2, Above), (2, 3, Below)]), [3, 1, 2]);
        assert_eq!(listing(&[(1, 2, Below), (1, 3, Below)]), [3, 2, 1]);
    }

    #[test]
    fn detaching_removes_one_link_or_all_of_a_windows() {
        let mut groups = OrderingGroups::default();
        groups.attach(key(1), key(2), GroupOrdering::Above);
        groups.attach(key(2), key(3), GroupOrdering::Above);
        groups.detach_from_parent(key(2));
        assert_eq!(groups.descendants(key(1)), []);
        assert_eq!(groups.descendants(key(2)), [key(3)]);
        groups.attach(key(1), key(2), GroupOrdering::Above);
        groups.detach_all(key(2));
        assert_eq!(groups.descendants(key(1)), []);
        assert_eq!(groups.descendants(key(2)), []);
        // The old links are gone for good: a former child can now take its former parent.
        assert!(groups.attach(key(3), key(2), GroupOrdering::Above));
    }
}
