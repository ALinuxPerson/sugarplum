//! The replies to the requests about structural regions.

use sugarplum_models::StructuralRegionId;
use sugarplum_skylight_protocol_base::reply;

use super::ReserveStructuralRegionIDRange;

reply! {
    /// The reply to [`ReserveStructuralRegionIDRange`](super::ReserveStructuralRegionIDRange): the range.
    ///
    /// - **Layout:** 44 bytes: a status of 0 and the first id as a `u64`, low word first.
    /// - **Samples:** 1 decoded, where the id is `0xfb3`.
    ReserveStructuralRegionIDRangeReply for ReserveStructuralRegionIDRange, 44 bytes
    status body {
        /// The first id of the range. The others follow it.
        first: StructuralRegionId,
    }
}
