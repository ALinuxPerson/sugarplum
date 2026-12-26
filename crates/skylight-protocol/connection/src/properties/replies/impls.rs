//! What the replies of the routines about a connection's properties and its application are made of.

use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::replies::ArrayRoutine;

use crate::GetConnectionProperty;

// 0 for an empty array in 11 of 11 replies, which does not show the unit. Bytes, as for the other property lists.
impl ArrayRoutine for GetConnectionProperty {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}
