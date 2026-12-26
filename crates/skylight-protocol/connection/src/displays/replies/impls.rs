//! What the replies of the routines about one display are made of.

use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::replies::{ArrayRoutine, WordsRoutine};

use crate::{CopyDisplayInfoDictionary, DisplayGetPresetCount, DisplayGetRefreshTiming};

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
