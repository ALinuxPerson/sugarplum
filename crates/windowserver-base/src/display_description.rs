//! The display configuration that clients know, and the seeds that number its changes.

use sugarplum_models::{DisplayChangedSeed, DisplayConfig};
use sugarplum_skylight_protocol::displays::display_state::{DisplaySeeds, DisplayStateSeed};

/// The display configuration clients were last told of, and its seeds. Requests that carry a seed are compared
/// against these, so everything that needs one asks [`DisplayDescription::seeds`].
pub(crate) struct DisplayDescription {
    config: DisplayConfig,
    seeds: DisplaySeeds,
}

impl DisplayDescription {
    /// The first configuration of a session, with the seeds the Big Sur reference VM had.
    pub(crate) const fn new(config: DisplayConfig) -> Self {
        Self {
            config,
            seeds: DisplaySeeds {
                state: DisplayStateSeed(8),
                changed: DisplayChangedSeed(4),
            },
        }
    }

    /// The seeds of `config`, the current configuration: new ones if it is not the one last described. No session changes
    /// its configuration yet.
    pub(crate) fn seeds(&mut self, config: DisplayConfig) -> DisplaySeeds {
        if config != self.config {
            self.config = config;
            self.seeds = DisplaySeeds {
                state: DisplayStateSeed(self.seeds.state.0.wrapping_add(1)),
                changed: DisplayChangedSeed(self.seeds.changed.0.wrapping_add(1)),
            };
        }
        self.seeds
    }
}
