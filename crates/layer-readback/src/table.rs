//! The windows whose layers are read back, and what the tick decides about them. No I/O and no Objective-C: the context
//! of a window (`C`) and its buffer (`B`) are type parameters, so the rules are tested with plain values.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use sugarplum_models::{PixelSize, Stride, WindowId};

use crate::present::Sent;
use crate::{ACTIVE_FOR, ACTIVE_TICK, IDLE_TICK};

/// A window whose layers are read back.
#[derive(Debug)]
pub struct Window<C, B> {
    /// The app's `CAContext` for the window.
    pub context: C,
    /// The window's current buffer, until a new context or a new size replaces it.
    pub buffer: Option<B>,
    /// The generation of the current buffer: only ever increases for this window, see [`Table::record`].
    generation: u32,
    /// The frames counted so far; only ever increases for this window.
    frames: u32,
    /// The last frame sent, which the tick sends again until the compositor takes it.
    sent: Option<Sent>,
    /// When the window's pixels last changed (or its context was set), which keeps the tick fast for a while.
    changed_at: Instant,
}

/// What one tick drew of a window, for [`Table::record`].
#[derive(Debug)]
pub struct Drawn<B> {
    /// The buffer made on this tick, if the old one was missing or the wrong size: a new file, so a new generation.
    pub new_buffer: Option<B>,
    /// Whether the pixels differ from the last frame (always so for a new buffer), and a frame is to be sent.
    pub changed: bool,
    /// The buffer's size in pixels.
    pub size: PixelSize,
    /// Bytes per row.
    pub stride: Stride,
}

/// What to do on one tick, from [`Table::begin_tick`].
#[derive(Debug)]
pub struct Begin<C, B> {
    /// Contexts of windows the compositor says are gone. The caller drops them **outside any lock**: releasing a
    /// `CAContext` may call back into SkyLight.
    pub removed: Vec<C>,
    /// The windows to draw: the id, its context and its buffer.
    pub work: Vec<(WindowId, C, Option<B>)>,
}

/// The windows by id, and whether a tick is scheduled.
#[derive(Debug)]
pub struct Table<C, B> {
    windows: BTreeMap<WindowId, Window<C, B>>,
    ticking: bool,
}

impl<C, B> Default for Table<C, B> {
    fn default() -> Self {
        Self {
            windows: BTreeMap::new(),
            ticking: false,
        }
    }
}

impl<C: Clone, B: Clone> Table<C, B> {
    /// The window `wid` now reads back `context`. A window that had a context keeps its counters (the next buffer gets
    /// a higher generation, never a repeated one) and loses its buffer and its unacknowledged frame, which belong to the
    /// old context.
    ///
    /// Returns the replaced context, to be dropped outside any lock, and whether the caller has to schedule the first
    /// tick (none was running).
    pub fn set(&mut self, wid: WindowId, context: C, now: Instant) -> (Option<C>, bool) {
        let previous = match self.windows.get_mut(&wid) {
            Some(window) => {
                window.buffer = None;
                window.sent = None;
                window.changed_at = now;
                Some(std::mem::replace(&mut window.context, context))
            }
            None => {
                self.windows.insert(
                    wid,
                    Window {
                        context,
                        buffer: None,
                        generation: 0,
                        frames: 0,
                        sent: None,
                        changed_at: now,
                    },
                );
                None
            }
        };
        (previous, !std::mem::replace(&mut self.ticking, true))
    }

    /// Start a tick: forget the windows in `gone` and say which windows to draw. With no window left the tick stops
    /// (`ticking` is false, and the next [`Table::set`] says to start one).
    pub fn begin_tick(&mut self, gone: &[WindowId]) -> Begin<C, B> {
        let removed = gone
            .iter()
            .filter_map(|wid| self.windows.remove(wid))
            .map(|window| window.context)
            .collect();
        if self.windows.is_empty() {
            self.ticking = false;
        }
        let work = self
            .windows
            .iter()
            .map(|(&wid, window)| (wid, window.context.clone(), window.buffer.clone()))
            .collect();
        Begin { removed, work }
    }

    /// Fold in what the tick drew for `wid`, and return the frame to send for it, if any: a new frame if the pixels
    /// changed, else the last frame again if it is not `acknowledged` and has waited [`crate::present::RESEND_AFTER`].
    /// `None` also if the window went in the meantime.
    ///
    /// A new buffer is a new file, and always raises the window's generation first, whatever came before it (an earlier
    /// buffer, another context, a rebuilt bitmap): the compositor remaps a window's file when a frame's size or
    /// generation differs from the last, so a new file with a repeated generation would be read from the old one.
    pub fn record(
        &mut self,
        wid: WindowId,
        drawn: Drawn<B>,
        now: Instant,
        acknowledged: impl Fn(&Sent) -> bool,
    ) -> Option<Sent> {
        let window = self.windows.get_mut(&wid)?;
        if let Some(buffer) = drawn.new_buffer {
            window.generation = window.generation.wrapping_add(1);
            window.buffer = Some(buffer);
            window.sent = None;
            window.changed_at = now;
        }
        if drawn.changed {
            window.frames = window.frames.wrapping_add(1);
            window.changed_at = now;
            let sent = Sent {
                wid,
                size: drawn.size,
                stride: drawn.stride,
                generation: window.generation,
                frame: window.frames,
                at: now,
            };
            window.sent = Some(sent);
            return Some(sent);
        }
        let sent = window.sent.as_mut()?;
        if sent.due(acknowledged(sent), now) {
            sent.at = now;
            return Some(*sent);
        }
        None
    }
}

impl<C, B> Table<C, B> {
    /// Whether no window is read back.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    /// The window `wid`, if it is read back.
    #[must_use]
    pub fn get(&self, wid: WindowId) -> Option<&Window<C, B>> {
        self.windows.get(&wid)
    }

    /// Whether a tick is scheduled.
    #[must_use]
    pub const fn ticking(&self) -> bool {
        self.ticking
    }

    /// How long until the next tick: [`ACTIVE_TICK`] if any window's pixels changed in the last [`ACTIVE_FOR`],
    /// otherwise [`IDLE_TICK`].
    #[must_use]
    pub fn next_delay(&self, now: Instant) -> Duration {
        if self
            .windows
            .values()
            .any(|window| now.saturating_duration_since(window.changed_at) < ACTIVE_FOR)
        {
            ACTIVE_TICK
        } else {
            IDLE_TICK
        }
    }
}

impl<C, B> Window<C, B> {
    /// The generation of the current buffer.
    #[must_use]
    pub const fn generation(&self) -> u32 {
        self.generation
    }

    /// The last frame sent, until a new buffer replaces it.
    #[must_use]
    pub const fn sent(&self) -> Option<&Sent> {
        self.sent.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::present::RESEND_AFTER;

    type TestTable = Table<&'static str, u8>;

    fn drawn(new_buffer: Option<u8>, changed: bool) -> Drawn<u8> {
        Drawn {
            new_buffer,
            changed,
            size: PixelSize::new(4, 4),
            stride: Stride(16),
        }
    }

    const WID: WindowId = WindowId(7);

    fn never(_: &Sent) -> bool {
        false
    }

    #[test]
    fn generations_and_frames_only_increase_across_new_contexts_and_buffers() {
        let t0 = Instant::now();
        let mut table = TestTable::default();
        table.set(WID, "first", t0);
        let one = table.record(WID, drawn(Some(1), true), t0, never).unwrap();
        assert_eq!((one.generation, one.frame), (1, 1));
        // A frame of the same buffer counts up.
        let two = table.record(WID, drawn(None, true), t0, never).unwrap();
        assert_eq!((two.generation, two.frame), (1, 2));
        // The app sets another context for the same window: the entry keeps its counters, so the new buffer is
        // generation 2 (before, it restarted at 1 and the compositor kept the old file mapped) and the frame is 3.
        let (previous, start) = table.set(WID, "second", t0);
        assert_eq!(previous, Some("first"));
        assert!(!start, "a tick is already running");
        assert!(table.get(WID).unwrap().sent().is_none());
        let three = table.record(WID, drawn(Some(2), true), t0, never).unwrap();
        assert_eq!((three.generation, three.frame), (2, 3));
        // A rebuilt bitmap (a new size) raises it again.
        let four = table.record(WID, drawn(Some(3), true), t0, never).unwrap();
        assert_eq!((four.generation, four.frame), (3, 4));
        assert_eq!(table.get(WID).unwrap().generation(), 3);
    }

    #[test]
    fn a_new_buffer_with_nothing_to_send_still_raises_the_generation() {
        // A blank new bitmap is not published, but it is a new file: the next frame must not repeat the old generation.
        let t0 = Instant::now();
        let mut table = TestTable::default();
        table.set(WID, "context", t0);
        let first = table.record(WID, drawn(Some(1), true), t0, never).unwrap();
        assert!(
            table
                .record(WID, drawn(Some(2), false), t0, never)
                .is_none()
        );
        let next = table.record(WID, drawn(None, true), t0, never).unwrap();
        assert!(next.generation > first.generation);
    }

    #[test]
    fn an_unacknowledged_frame_is_sent_again_after_the_resend_delay_until_it_is_acknowledged() {
        let t0 = Instant::now();
        let mut table = TestTable::default();
        table.set(WID, "context", t0);
        let sent = table.record(WID, drawn(Some(1), true), t0, never).unwrap();
        // Unchanged pixels: nothing before the delay, the same frame after it, with the clock restarted.
        assert!(
            table
                .record(WID, drawn(None, false), t0 + RESEND_AFTER / 2, never)
                .is_none()
        );
        let again = table
            .record(WID, drawn(None, false), t0 + RESEND_AFTER, never)
            .unwrap();
        assert_eq!(
            (again.generation, again.frame),
            (sent.generation, sent.frame)
        );
        assert!(
            table
                .record(
                    WID,
                    drawn(None, false),
                    t0 + RESEND_AFTER + RESEND_AFTER / 2,
                    never
                )
                .is_none()
        );
        // Acknowledged: never again.
        assert!(
            table
                .record(WID, drawn(None, false), t0 + RESEND_AFTER * 10, |_| true)
                .is_none()
        );
    }

    #[test]
    fn a_window_the_compositor_says_is_gone_is_dropped_and_never_resent_and_the_tick_stops_with_the_last_window()
     {
        let t0 = Instant::now();
        let mut table = TestTable::default();
        let (_, start) = table.set(WindowId(1), "one", t0);
        assert!(start, "the first window starts the tick");
        let (_, start) = table.set(WindowId(2), "two", t0);
        assert!(!start);
        table.record(WindowId(1), drawn(Some(1), true), t0, never);
        // Window 1 is gone: its context comes back to be dropped outside the lock, and nothing is drawn or sent for it.
        let begin = table.begin_tick(&[WindowId(1), WindowId(99)]);
        assert_eq!(begin.removed, ["one"]);
        assert_eq!(
            begin.work.iter().map(|work| work.0).collect::<Vec<_>>(),
            [WindowId(2)]
        );
        assert!(table.ticking());
        assert!(
            table
                .record(
                    WindowId(1),
                    drawn(None, false),
                    t0 + RESEND_AFTER * 4,
                    never
                )
                .is_none()
        );
        // The last window goes: the tick stops, and the next context starts one again.
        let begin = table.begin_tick(&[WindowId(2)]);
        assert_eq!(begin.removed, ["two"]);
        assert!(begin.work.is_empty());
        assert!(table.is_empty());
        assert!(!table.ticking());
        let (_, start) = table.set(WindowId(3), "three", t0);
        assert!(start);
        assert!(table.ticking());
    }

    #[test]
    fn a_gone_window_that_comes_back_starts_from_nothing() {
        // `WindowGone` forgets the counters too; a window id the compositor reuses is a new window.
        let t0 = Instant::now();
        let mut table = TestTable::default();
        table.set(WID, "old", t0);
        table.record(WID, drawn(Some(1), true), t0, never);
        table.begin_tick(&[WID]);
        table.set(WID, "new", t0);
        let sent = table.record(WID, drawn(Some(1), true), t0, never).unwrap();
        assert_eq!((sent.generation, sent.frame), (1, 1));
    }

    #[test]
    fn the_tick_is_fast_for_a_second_after_a_change_and_slow_otherwise() {
        let t0 = Instant::now();
        let mut table = TestTable::default();
        // No window: nothing is changing.
        assert_eq!(table.next_delay(t0), IDLE_TICK);
        table.set(WID, "context", t0);
        // A new context counts as a change.
        assert_eq!(table.next_delay(t0), ACTIVE_TICK);
        assert_eq!(
            table.next_delay(t0 + ACTIVE_FOR - Duration::from_millis(1)),
            ACTIVE_TICK
        );
        assert_eq!(table.next_delay(t0 + ACTIVE_FOR), IDLE_TICK);
        // Unchanged pixels do not extend it; a changed frame does.
        table.record(
            WID,
            drawn(Some(1), true),
            t0 + Duration::from_secs(2),
            |_| true,
        );
        assert_eq!(
            table.next_delay(t0 + Duration::from_secs(2) + ACTIVE_FOR / 2),
            ACTIVE_TICK
        );
        table.record(WID, drawn(None, false), t0 + Duration::from_secs(3), |_| {
            true
        });
        assert_eq!(table.next_delay(t0 + Duration::from_secs(3)), IDLE_TICK);
        // One busy window among idle ones is enough.
        table.set(WindowId(8), "other", t0 + Duration::from_secs(3));
        assert_eq!(table.next_delay(t0 + Duration::from_secs(3)), ACTIVE_TICK);
    }
}
