//! What `SetNotifications` does to a connection's notification bits.

use super::SetNotifications;
use crate::session::Word;

impl SetNotifications {
    /// The word every connection starts with.
    pub const INITIAL: Word = Word(0x10);

    /// The connection's word after this request, as the stub computes it.
    #[must_use]
    pub const fn apply(&self, old: Word) -> Word {
        Word((self.set.0 & 0x24_d01e) | ((!self.clear.0 | 0xffdb_2fe1) & old.0))
    }
}
