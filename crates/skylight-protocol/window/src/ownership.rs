//! Who owns a window, and who has rights to it.

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::wire;

pub use replies::*;
pub use requests::*;

/// One of the rights to a window that [`GetWindowRightHolder`] asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowRight(pub u32);

impl WindowRight {
    /// Whether the server knows the right: 1, 2 or 4. The stub reads the owner for 1, and for 2 and 4 a connection of their
    /// own, or the owner if there is none. What the two allow is not known.
    #[must_use]
    pub const fn is_known(self) -> bool {
        matches!(self.0, 1 | 2 | 4)
    }
}

wire!(newtype Field: WindowRight);
