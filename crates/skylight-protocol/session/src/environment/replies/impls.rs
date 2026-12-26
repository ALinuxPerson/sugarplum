//! What the replies of the routines about the session are made of.

use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::replies::ArrayRoutine;

use crate::GetDevices;

// The count is the byte length: 827 in 11 of 11 replies.
impl ArrayRoutine for GetDevices {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}
