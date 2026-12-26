//! What the replies of the routines about Spaces are made of.

use sugarplum_skylight_protocol_base::replies::ArrayRoutine;

use crate::{CopySpaces, CopySpacesForWindows};

// The count is the number of `u64` ids: 1 for 8 bytes in 50 of 50 replies.
impl ArrayRoutine for CopySpaces {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = size_of::<u64>();
}

// The count is the number of `u64` ids: 1 for 8 bytes in 38 of 42 replies, 0 for none in 4.
impl ArrayRoutine for CopySpacesForWindows {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = size_of::<u64>();
}
