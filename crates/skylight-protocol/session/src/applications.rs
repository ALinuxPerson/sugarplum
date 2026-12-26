//! The applications that clients register, and which of them is the front one.

mod replies;
mod requests;

use bitflags::bitflags;
use sugarplum_skylight_protocol_base::wire;

pub use replies::*;
pub use requests::*;

bitflags! {
    /// How an app is doing that may have stopped taking its events: empty for one that takes them. Read from the server's
    /// binary, which sets three bits.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct UnresponsiveFlags: u32 {
        /// The bits that are not understood.
        const UNDECODED = 0x1 | 0x2 | 0x4;
    }
}

wire!(bitflags Field: UnresponsiveFlags);

#[cfg(test)]
mod tests;
