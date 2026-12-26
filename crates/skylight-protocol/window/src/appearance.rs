//! How a window looks: its opacity, resolution, color space and shadow.

mod replies;
mod requests;

use std::time::Duration;

use sugarplum_skylight_protocol_base::body::Field;

pub use replies::*;
pub use requests::*;

/// How long a fade takes, which is an `f32` of seconds on the wire.
///
/// It keeps the number as sent beside the time, and is encoded from it: a [`Duration`] rounds to nanoseconds, and cannot hold
/// every `f32`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FadeTime {
    time: Option<Duration>,
    sent: f32,
}

impl FadeTime {
    /// The fade time an app sends as this many seconds.
    #[must_use]
    pub fn from_secs_f32(sent: f32) -> Self {
        // `f32::max` makes a 0 of NaN, which is no time.
        let time = Duration::try_from_secs_f32(sent.max(0.0))
            .ok()
            .filter(|_| !sent.is_nan());
        Self { time, sent }
    }

    /// The time: zero for a negative number, and `None` for NaN, infinity and a number too large for a [`Duration`].
    #[must_use]
    pub const fn time(self) -> Option<Duration> {
        self.time
    }

    /// The number of seconds as sent, for a log.
    #[must_use]
    pub const fn as_sent(self) -> f32 {
        self.sent
    }
}

impl Field for FadeTime {
    fn from_word(word: u32) -> Self {
        Self::from_secs_f32(f32::from_word(word))
    }
    fn word(self) -> u32 {
        self.sent.word()
    }
}

#[cfg(test)]
mod tests;
