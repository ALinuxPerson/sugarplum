//! The relay's handle table: the rights it keeps for other processes' ports, named by small numbers.

use sugarplum_models::PortHandle;

/// Rights the relay holds, by the nonzero handle it told the server. A freed slot is reused by the next insert, so the
/// table never fills up while rights come and go, and resolving a handle is one index. Because a handle number can name
/// a later right, the relay frees each handle exactly once, and a reply may name only a handle owned by its own request
/// (on the control socket) or its own connection: a stale handle is refused, or at worst names a later right of the same
/// connection, never another client's.
#[derive(Debug)]
pub struct HandleTable<T> {
    slots: Vec<Option<T>>,
    /// Indexes of empty slots, most recently freed last.
    free: Vec<u32>,
}

impl<T> Default for HandleTable<T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
        }
    }
}

impl<T> HandleTable<T> {
    /// Keep `right` and return its handle, or `None` when the handles below the memory range run out.
    pub fn insert(&mut self, right: T) -> Option<PortHandle> {
        if let Some(index) = self.free.pop() {
            self.slots[index as usize] = Some(right);
            return Some(PortHandle(index + 1));
        }
        let index = u32::try_from(self.slots.len()).ok()?;
        if index + 1 >= PortHandle::MEMORY_BASE.0 {
            return None;
        }
        self.slots.push(Some(right));
        Some(PortHandle(index + 1))
    }

    fn index(handle: PortHandle) -> Option<usize> {
        handle.0.checked_sub(1).map(|index| index as usize)
    }

    /// The right behind a handle.
    pub fn get(&self, handle: PortHandle) -> Option<&T> {
        self.slots.get(Self::index(handle)?)?.as_ref()
    }

    /// Forget a handle and return its right, which the caller now owns.
    pub fn remove(&mut self, handle: PortHandle) -> Option<T> {
        let index = Self::index(handle)?;
        let right = self.slots.get_mut(index)?.take()?;
        self.free.push(u32::try_from(index).ok()?);
        Some(right)
    }

    /// How many rights are kept.
    pub const fn len(&self) -> usize {
        self.slots.len() - self.free.len()
    }

    /// Whether no right is kept.
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_are_nonzero_reuse_freed_slots_and_stop_below_the_memory_range() {
        let mut table = HandleTable::default();
        let first = table.insert('a').unwrap();
        let second = table.insert('b').unwrap();
        assert_eq!((first, second), (PortHandle(1), PortHandle(2)));
        assert_eq!(table.remove(first), Some('a'));
        assert_eq!(table.get(first), None);
        assert_eq!(table.remove(first), None, "a handle is freed once");
        // The freed slot is the next handle: the table does not grow while rights come and go.
        assert_eq!(table.insert('c'), Some(PortHandle(1)));
        assert_eq!(table.insert('d'), Some(PortHandle(3)));
        assert_eq!((table.get(second), table.len()), (Some(&'b'), 3));
        assert_eq!(table.get(PortHandle::NULL), None);
        assert_eq!(table.remove(PortHandle(99)), None);
    }
}
