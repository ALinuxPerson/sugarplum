//! What the replies of the routines about a connection's events are made of.

use sugarplum_skylight_protocol_base::replies::ArrayRoutine;

use crate::GetPortStreamOutofline;

// The count is the byte length in all 1777 replies, 936 of them not empty.
impl ArrayRoutine for GetPortStreamOutofline {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = 1;
}
