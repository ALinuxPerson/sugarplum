//! Points in time on the clock WindowServer and its clients share.

use std::time::Duration;

/// A point on the host's monotonic clock.
///
/// Linux's `CLOCK_MONOTONIC` and `mach_absolute_time` under Darling read the same clock, so a time taken in either
/// process can be compared with one from the other. The wire and Apple's events carry it as whole nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HostTime(Duration);

impl HostTime {
    /// The time `since_start` after the clock's start.
    #[inline]
    pub const fn new(since_start: Duration) -> Self {
        Self(since_start)
    }

    /// The time `nanos` nanoseconds after the clock's start.
    #[inline]
    pub const fn from_nanos(nanos: u64) -> Self {
        Self(Duration::from_nanos(nanos))
    }

    /// Nanoseconds since the clock's start, or [`u64::MAX`] past what fits (584 years).
    #[inline]
    pub fn as_nanos(self) -> u64 {
        u64::try_from(self.0.as_nanos()).unwrap_or(u64::MAX)
    }

    /// How long after `earlier` this is: zero if `earlier` is the later of the two.
    #[inline]
    pub const fn saturating_duration_since(self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nanoseconds_round_trip_and_saturate() {
        for nanos in [0, 1, 999_999_999, 1_000_000_000, u64::MAX - 1, u64::MAX] {
            assert_eq!(HostTime::from_nanos(nanos).as_nanos(), nanos);
        }
        let last = HostTime::from_nanos(u64::MAX);
        let past = HostTime::new(Duration::from_nanos(u64::MAX) + Duration::from_nanos(1));
        assert!(past > last);
        assert_eq!(past.as_nanos(), u64::MAX);
        assert_eq!(HostTime::default(), HostTime::from_nanos(0));
    }

    #[test]
    fn the_time_since_a_later_point_is_zero() {
        let earlier = HostTime::new(Duration::from_millis(250));
        let later = HostTime::from_nanos(1_000_000_001);
        assert_eq!(
            later.saturating_duration_since(earlier),
            Duration::from_nanos(750_000_001)
        );
        assert_eq!(earlier.saturating_duration_since(later), Duration::ZERO);
        assert_eq!(later.saturating_duration_since(later), Duration::ZERO);
    }
}
