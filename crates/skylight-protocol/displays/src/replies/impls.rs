//! What the replies of the routines about the displays are made of.

use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::replies::{ArrayRoutine, WordsRoutine};

use crate::{
    CopyDisplayInfoDictionary, DisplayGetPresetCount, DisplayGetRefreshTiming,
    GetDisplaySystemState,
};

// The count is the byte length: 3036 in the one reply.
impl ArrayRoutine for CopyDisplayInfoDictionary {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}

impl WordsRoutine for DisplayGetPresetCount {
    const REPLY_WORDS: usize = 1;
}

impl WordsRoutine for DisplayGetRefreshTiming {
    const REPLY_WORDS: usize = 4;
}

// The count is the byte length: 2534 in 43 replies, 0 in 2430. The array is an encoded `DisplaySystemState`, or empty.
impl ArrayRoutine for GetDisplaySystemState {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = 1;
}
