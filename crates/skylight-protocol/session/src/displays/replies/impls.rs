//! What the replies of the routines about the displays are made of.

use sugarplum_skylight_protocol_base::replies::ArrayRoutine;

use crate::GetDisplaySystemState;

// The count is the byte length: 2534 in 43 replies, 0 in 2430. The array is an encoded `DisplaySystemState`, or empty.
impl ArrayRoutine for GetDisplaySystemState {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = 1;
}
