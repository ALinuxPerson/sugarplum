//! The relay's handle table: the rights it keeps for other processes' ports, named by small numbers.

use std::collections::HashMap;

use sugarplum_models::PortHandle;

/// Rights the relay holds, by the nonzero handle it told the server. Handles count up from one and are not
/// reused, so a stale handle in a late reply never names another port.
#[derive(Debug)]
pub struct HandleTable<T> {
    next: u32,
    rights: HashMap<PortHandle, T>,
}

impl<T> Default for HandleTable<T> {
    fn default() -> Self {
        Self {
            next: 1,
            rights: HashMap::new(),
        }
    }
}

impl<T: Copy> HandleTable<T> {
    /// Keep `right` and return its handle, or `None` when the handles below the memory range run out.
    pub fn insert(&mut self, right: T) -> Option<PortHandle> {
        if self.next >= PortHandle::MEMORY_BASE.0 {
            return None;
        }
        let handle = PortHandle(self.next);
        self.next += 1;
        self.rights.insert(handle, right);
        Some(handle)
    }

    /// The right behind a handle.
    pub fn get(&self, handle: PortHandle) -> Option<T> {
        self.rights.get(&handle).copied()
    }

    /// Forget a handle and return its right.
    pub fn remove(&mut self, handle: PortHandle) -> Option<T> {
        self.rights.remove(&handle)
    }

    /// How many rights are kept.
    pub fn len(&self) -> usize {
        self.rights.len()
    }

    /// Whether no right is kept.
    pub fn is_empty(&self) -> bool {
        self.rights.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_are_nonzero_never_reused_and_stop_below_the_memory_range() {
        let mut table = HandleTable::default();
        let first = table.insert('a').unwrap();
        let second = table.insert('b').unwrap();
        assert_eq!((first, second), (PortHandle(1), PortHandle(2)));
        assert_eq!(table.remove(first), Some('a'));
        assert_eq!(table.get(first), None);
        assert_eq!(table.insert('c'), Some(PortHandle(3)));
        assert_eq!((table.get(second), table.len()), (Some('b'), 2));
        table.next = PortHandle::MEMORY_BASE.0;
        assert_eq!(table.insert('d'), None);
    }
}
