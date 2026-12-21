//! Ordering groups: windows of one connection attached to a parent window, which move with it
//! (`SLSAddWindowToWindowOrderingGroup`). WindowServer owns them, as it owns the stacking.

use std::collections::HashMap;

use sugarplum_models::GroupOrdering;

use crate::WindowKey;

/// Which windows are attached to which.
#[derive(Default)]
pub(crate) struct OrderingGroups {
    /// Parent to children in the order they were attached.
    children: HashMap<WindowKey, Vec<(WindowKey, GroupOrdering)>>,
    /// Child to parent. A window has at most one.
    parent: HashMap<WindowKey, WindowKey>,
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
