//! What the replies of the routines about the session are made of.

use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::replies::ArrayRoutine;

use crate::{CopySessionClientDictionary, GetDevices};

// The count is the byte length: 827 in 11 of 11 replies.
impl ArrayRoutine for GetDevices {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}

// The count is the byte length: 427 in 20 of 20 replies.
impl ArrayRoutine for CopySessionClientDictionary {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}
