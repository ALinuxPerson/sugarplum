//! The events a connection gets: which ones, how it fetches them, and what decides what they say.

mod replies;
mod requests;

use bitflags::bitflags;
use sugarplum_skylight_protocol_base::wire;

pub use requests::*;

bitflags! {
    /// How [`SetEventCapture`] captures events. Read from the server's binary, which knows four bits; the name is ours.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct EventCaptureOptions: u32 {
        /// No other connection may capture events meanwhile.
        const EXCLUSIVE = 0x4;
        /// The bits that are not understood.
        const UNDECODED = 0x1 | 0x2 | 0x1_0000;
    }
}

wire!(bitflags Field: EventCaptureOptions);

#[cfg(test)]
mod tests;
