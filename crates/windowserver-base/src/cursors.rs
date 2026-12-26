//! The names of the cursors that every connection can use, and the seed of the current cursor. The names for one connection
//! alone are on that connection.

use std::collections::BTreeSet;

use sugarplum_skylight_protocol::connection::CursorSeed;

/// The cursor names registered before any client registers one: the ones the recordings asked about and always found (16 and
/// 4 replies). `com.apple.cursor.34`, found in 1 of 4, is not among them: TextEdit registers it itself where it is not found
/// (`RegisterCursorImages`), and the one time it was found is in the recording made minutes after another TextEdit had.
const SYSTEM_CURSORS: [&str; 2] = [
    "com.apple.coregraphics.Arrow",
    "com.apple.coregraphics.IBeam",
];

/// The cursors that clients registered for the session.
#[derive(Debug, Default)]
pub(crate) struct Cursors {
    /// `RegisterCursorImages`: the names of the cursors that are for every connection. They outlive the one that registered
    /// them.
    pub names: BTreeSet<String>,
    /// How many times a cursor was taken as it was registered, also one for its connection alone. It wraps.
    pub seed: CursorSeed,
}

impl Cursors {
    /// Whether every connection can use a cursor by this name: one registered for the session or one of the system's.
    pub fn knows(&self, name: &str) -> bool {
        self.names.contains(name) || SYSTEM_CURSORS.contains(&name)
    }

    /// Count a cursor that was taken as it was registered.
    pub const fn count_taken(&mut self) {
        self.seed.0 = self.seed.0.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seed_starts_again_at_0_after_the_last_number() {
        let mut cursors = Cursors {
            seed: CursorSeed(u32::MAX - 1),
            ..Cursors::default()
        };
        cursors.count_taken();
        assert_eq!(cursors.seed, CursorSeed(u32::MAX));
        cursors.count_taken();
        assert_eq!(cursors.seed, CursorSeed(0));
    }
}
