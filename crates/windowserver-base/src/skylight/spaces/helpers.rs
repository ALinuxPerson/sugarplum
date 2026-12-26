//! What the routines about Spaces use to answer.

use sugarplum_models::SpaceId;

/// The ids of Spaces as a reply has them.
pub(super) fn space_ids(spaces: &[SpaceId]) -> Vec<u8> {
    spaces
        .iter()
        .flat_map(|space| space.0.to_le_bytes())
        .collect()
}
