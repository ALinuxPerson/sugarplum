use std::collections::VecDeque;

/// Events waiting for one reader, and whether it has been woken for them.
pub struct EventQueue<T> {
    events: VecDeque<T>,
    wake_pending: bool,
}

impl<T> EventQueue<T> {
    /// An empty queue.
    pub const fn new() -> Self {
        Self {
            events: VecDeque::new(),
            wake_pending: false,
        }
    }

    /// Queue an event and return the depth and whether the consumer needs a wakeup.
    pub fn push(&mut self, event: T) -> (usize, bool) {
        self.events.push_back(event);
        let wake = !std::mem::replace(&mut self.wake_pending, true);
        (self.events.len(), wake)
    }

    /// Attaching the Mach port after input arrived still needs to wake the reader.
    pub fn attached(&mut self) -> bool {
        if self.events.is_empty() {
            return false;
        }
        self.wake_pending = true;
        true
    }

    /// HIToolbox drains until it sees an empty queue, at which point it can sleep.
    pub fn pop(&mut self) -> Option<T> {
        let next = self.events.pop_front();
        if next.is_none() {
            self.wake_pending = false;
        }
        next
    }

    /// The reader could not be woken, so the next push wakes it again.
    pub const fn wake_failed(&mut self) {
        self.wake_pending = false;
    }
}

impl<T> Default for EventQueue<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::EventQueue;

    #[test]
    fn coalesces_wakes_until_reader_drains() {
        let mut queue = EventQueue::new();
        assert!(!queue.attached());
        assert_eq!(queue.push("first"), (1, true));
        assert!(queue.attached());
        assert_eq!(queue.push("second"), (2, false));
        assert_eq!(queue.pop(), Some("first"));
        assert_eq!(queue.pop(), Some("second"));
        assert_eq!(queue.pop(), None);
        assert_eq!(queue.push("third"), (1, true));
        queue.wake_failed();
        assert_eq!(queue.push("fourth"), (2, true));
    }
}
