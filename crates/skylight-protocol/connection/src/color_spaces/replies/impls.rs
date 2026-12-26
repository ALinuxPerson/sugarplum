//! What the replies of the routines about color spaces are made of.

use sugarplum_skylight_protocol_base::replies::ArrayRoutine;

use crate::CopyColorSpace;
use crate::color_spaces::SerializedColorSpace;

// The count is the byte length: 3834 in 34 replies, 61 in 16.
impl ArrayRoutine for CopyColorSpace {
    type Array = SerializedColorSpace;
    const BYTES_PER_COUNT: usize = 1;
}
