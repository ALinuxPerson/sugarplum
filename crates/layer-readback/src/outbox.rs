//! The frames waiting for the writer thread.

use std::collections::VecDeque;

use sugarplum_models::WindowId;

use crate::present::Sent;

/// How many windows' frames the queue holds: the compositor's limit on the windows of one connection.
pub const CAPACITY: usize = 64;

/// A bounded queue of frames in which a newer frame of a window replaces its unsent older one, so the writer never has
/// more than one frame per window to send and a stalled compositor costs the app nothing but that.
///
/// A full queue makes room for a frame of a new window by dropping the oldest entry; a frame dropped that way was not
/// acknowledged, so the tick sends it again.
#[derive(Debug)]
pub struct Outbox {
    frames: VecDeque<Sent>,
    capacity: usize,
}

impl Default for Outbox {
    fn default() -> Self {
        Self::new(CAPACITY)
    }
}

impl Outbox {
    /// An empty queue for up to `capacity` windows.
    #[must_use]
    pub const fn new(capacity: usize) -> Self {
        Self {
            frames: VecDeque::new(),
            capacity,
        }
    }

    /// Queue `frame`. It takes the place of the window's unsent frame if there is one, else the end of the line, after
    /// dropping the oldest entry if the queue is full. Returns the frame that was dropped, if any.
    pub fn push(&mut self, frame: Sent) -> Option<Sent> {
        if let Some(slot) = self
            .frames
            .iter_mut()
            .find(|queued| queued.wid == frame.wid)
        {
            return Some(std::mem::replace(slot, frame));
        }
        let dropped = if self.frames.len() >= self.capacity {
            self.frames.pop_front()
        } else {
            None
        };
        self.frames.push_back(frame);
        dropped
    }

    /// Take every queued frame, oldest first.
    pub fn drain(&mut self) -> Vec<Sent> {
        self.frames.drain(..).collect()
    }

    /// Drop the window's unsent frame, if any.
    pub fn remove(&mut self, wid: WindowId) -> Option<Sent> {
        let at = self.frames.iter().position(|queued| queued.wid == wid)?;
        self.frames.remove(at)
    }

    /// Whether nothing is queued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// How many frames are queued.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.frames.len()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use sugarplum_models::{BufferGeneration, FrameNumber, PixelSize, Stride};

    use super::*;

    fn frame(wid: u32, frame: u32) -> Sent {
        Sent {
            wid: WindowId(wid),
            size: PixelSize::new(10, 10),
            stride: Stride(40),
            generation: BufferGeneration(1),
            frame: FrameNumber(frame),
            at: Instant::now(),
        }
    }

    fn drained(outbox: &mut Outbox) -> Vec<(u32, u32)> {
        outbox
            .drain()
            .into_iter()
            .map(|sent| (sent.wid.0, sent.frame.0))
            .collect()
    }

    #[test]
    fn a_newer_frame_of_a_window_replaces_its_unsent_older_one_in_place() {
        let mut outbox = Outbox::new(8);
        assert!(outbox.push(frame(1, 1)).is_none());
        assert!(outbox.push(frame(2, 1)).is_none());
        let replaced = outbox
            .push(frame(1, 2))
            .expect("the older frame of window 1");
        assert_eq!(replaced.frame, FrameNumber(1));
        assert_eq!(outbox.len(), 2);
        assert_eq!(drained(&mut outbox), [(1, 2), (2, 1)]);
        assert!(outbox.is_empty());
    }

    #[test]
    fn the_queue_is_bounded_and_drops_the_oldest_window_to_make_room() {
        let mut outbox = Outbox::new(3);
        for wid in 1..=3 {
            assert!(outbox.push(frame(wid, 1)).is_none());
        }
        // Replacing a window's frame needs no room.
        assert!(outbox.push(frame(3, 2)).is_some());
        assert_eq!(outbox.len(), 3);
        // A fourth window pushes out the oldest, however many frames come.
        let dropped = outbox.push(frame(4, 1)).expect("the oldest frame");
        assert_eq!(dropped.wid, WindowId(1));
        for newer in 2..1000 {
            outbox.push(frame(4, newer));
        }
        assert_eq!(outbox.len(), 3);
        assert_eq!(drained(&mut outbox), [(2, 1), (3, 2), (4, 999)]);
    }

    #[test]
    fn a_removed_window_leaves_the_queue() {
        let mut outbox = Outbox::new(8);
        outbox.push(frame(1, 1));
        outbox.push(frame(2, 1));
        assert_eq!(
            outbox.remove(WindowId(1)).map(|sent| sent.wid),
            Some(WindowId(1))
        );
        assert!(outbox.remove(WindowId(1)).is_none());
        assert_eq!(drained(&mut outbox), [(2, 1)]);
    }
}
