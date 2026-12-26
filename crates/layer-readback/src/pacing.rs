//! When the windows with surfaces are drawn. No I/O and no clock of its own: the caller says what time it is.

use std::time::{Duration, Instant};

use crate::IDLE_TICK;

/// How long to wait between two passes: the shortest interval while the pixels change, and twice as long after each pass
/// that found nothing new.
#[derive(Clone, Copy, Debug)]
struct Backoff {
    interval: Duration,
}

impl Backoff {
    /// The shortest interval, one frame at 60 Hz.
    const MIN: Duration = Duration::from_millis(16);
    /// The longest interval.
    const MAX: Duration = Duration::from_secs(1);

    const fn reset(&mut self) {
        self.interval = Self::MIN;
    }

    fn record(&mut self, changed: bool) {
        self.interval = if changed {
            Self::MIN
        } else {
            (self.interval * 2).min(Self::MAX)
        };
    }
}

/// What the passes did over one reporting period.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Passes run.
    pub passes: u32,
    /// Frames published.
    pub published: u32,
    /// Passes that published nothing.
    pub skipped: u32,
}

/// When the next pass over the windows with surfaces is due.
#[derive(Debug)]
pub struct Pacing {
    backoff: Backoff,
    /// Whether the last pass left something that only another pass can finish.
    unfinished: bool,
    /// When the last pass started.
    last: Option<Instant>,
    /// When the scheduled pass is due. A pass whose time is not this one was replaced by an earlier one.
    pending: Option<Instant>,
    summary: Summary,
    /// When `summary` started counting.
    counting_since: Option<Instant>,
}

impl Default for Pacing {
    fn default() -> Self {
        Self {
            backoff: Backoff {
                interval: Backoff::MIN,
            },
            unfinished: false,
            last: None,
            pending: None,
            summary: Summary::default(),
            counting_since: None,
        }
    }
}

impl Pacing {
    /// The least time between scheduling a pass and running it, so that the run loop gets to other work in between.
    const GAP: Duration = Duration::from_millis(4);

    /// The time between summaries.
    const SUMMARY_INTERVAL: Duration = Duration::from_secs(10);

    /// How long after the start of the last pass the next one is due. A pass that left something unfinished is not put off
    /// for longer than [`IDLE_TICK`].
    pub fn interval(&self) -> Duration {
        if self.unfinished {
            self.backoff.interval.min(IDLE_TICK)
        } else {
            self.backoff.interval
        }
    }

    /// Go back to the shortest interval, because something happened that may change the pixels.
    pub const fn reset(&mut self) {
        self.backoff.reset();
    }

    /// The time to run a pass at, or `None` if one is scheduled that is no later. The caller schedules it and calls
    /// [`Pacing::begin`] with this time when it comes.
    pub fn schedule(&mut self, now: Instant) -> Option<Instant> {
        let due = self
            .last
            .map_or(now, |last| (last + self.interval()).max(now + Self::GAP));
        if self.pending.is_some_and(|pending| pending <= due) {
            return None;
        }
        self.pending = Some(due);
        Some(due)
    }

    /// Whether the pass that was scheduled for `due` is to run: not if an earlier one took its place.
    pub fn begin(&mut self, due: Instant, now: Instant) -> bool {
        if self.pending != Some(due) {
            return false;
        }
        self.pending = None;
        self.last = Some(now);
        true
    }

    /// Record a pass that published `published` frames, and whether it left something `unfinished`. Returns what the passes
    /// did since the last summary, once every ten seconds.
    pub fn end(&mut self, published: u32, unfinished: bool, now: Instant) -> Option<Summary> {
        self.backoff.record(published > 0);
        self.unfinished = unfinished;
        self.summary.passes += 1;
        self.summary.published += published;
        self.summary.skipped += u32::from(published == 0);
        let since = *self.counting_since.get_or_insert(now);
        if now.duration_since(since) < Self::SUMMARY_INTERVAL {
            return None;
        }
        self.counting_since = Some(now);
        Some(std::mem::take(&mut self.summary))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// Run the pass that `pacing` schedules at `now`, as if on time. Returns when it ran.
    fn pass(pacing: &mut Pacing, now: Instant, published: u32, unfinished: bool) -> Instant {
        let due = pacing.schedule(now).expect("no pass is scheduled");
        assert!(pacing.begin(due, due));
        pacing.end(published, unfinished, due);
        due
    }

    #[test]
    fn the_interval_doubles_to_a_second_and_goes_back_on_a_change_or_a_reset() {
        let mut pacing = Pacing::default();
        let mut now = Instant::now();
        let mut intervals = Vec::new();
        for _ in 0..8 {
            now = pass(&mut pacing, now, 0, false);
            intervals.push(pacing.interval().as_millis());
        }
        assert_eq!(intervals, [32, 64, 128, 256, 512, 1000, 1000, 1000]);
        now = pass(&mut pacing, now, 1, false);
        assert_eq!(pacing.interval(), ms(16));
        pass(&mut pacing, now, 0, false);
        pacing.reset();
        assert_eq!(pacing.interval(), ms(16));
    }

    #[test]
    fn a_pass_with_something_unfinished_is_followed_by_one_soon() {
        let mut pacing = Pacing::default();
        let mut now = Instant::now();
        for _ in 0..8 {
            now = pass(&mut pacing, now, 0, true);
        }
        assert_eq!(pacing.interval(), IDLE_TICK);
        pass(&mut pacing, now, 0, false);
        assert_eq!(pacing.interval(), ms(1000));
    }

    #[test]
    fn a_reset_replaces_a_far_pass_with_a_near_one() {
        let mut pacing = Pacing::default();
        let mut now = Instant::now();
        for _ in 0..8 {
            now = pass(&mut pacing, now, 0, false);
        }
        let far = pacing.schedule(now + ms(1)).unwrap();
        assert_eq!(far, now + ms(1000));
        assert_eq!(pacing.schedule(now + ms(2)), None);
        pacing.reset();
        let near = pacing.schedule(now + ms(100)).unwrap();
        assert_eq!(near, now + ms(104));
        assert!(pacing.begin(near, near));
        assert!(!pacing.begin(far, far));
    }

    #[test]
    fn a_summary_comes_every_ten_seconds() {
        let mut pacing = Pacing::default();
        let start = Instant::now();
        assert_eq!(pacing.end(2, false, start), None);
        assert_eq!(pacing.end(0, false, start + ms(9_999)), None);
        let summary = Summary {
            passes: 3,
            published: 3,
            skipped: 1,
        };
        assert_eq!(pacing.end(1, false, start + ms(10_000)), Some(summary));
        assert_eq!(pacing.end(1, false, start + ms(10_001)), None);
    }
}
