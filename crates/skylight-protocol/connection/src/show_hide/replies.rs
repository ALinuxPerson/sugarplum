//! The replies to the requests about showing and hiding apps.

use sugarplum_models::ProcessSerialNumber;
use sugarplum_skylight_protocol_base::reply;

use super::{DequeueHideOrShowServiceReq, ServiceRequestId};

reply! {
    /// The reply to [`DequeueHideOrShowServiceReq`](super::DequeueHideOrShowServiceReq): the request.
    ///
    /// - **Layout:** 52 bytes: a status of 0, the operation, the request's id and the process serial number (high, low).
    ///
    /// Our server answers zeros when no request waits.
    DequeueHideOrShowServiceReqReply for DequeueHideOrShowServiceReq, 52 bytes
    status body {
        /// The operation: 2 to hide and 3 to show.
        op: u32,
        /// The id to complete the request by.
        id: ServiceRequestId,
        /// The process that is to show or hide.
        psn: ProcessSerialNumber,
    }
}
