//! The requests about showing and hiding apps.

use sugarplum_models::ProcessSerialNumber;
use sugarplum_skylight_protocol_base::request;

use super::{DequeueHideOrShowServiceReqReply, ServiceRequestId};

request! {
    /// `CompleteServiceReq` (29341): an app says it has done a show or hide request.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 10, with request ids such as `0xc`.
    #[derive(Copy)]
    CompleteServiceReq = 29341 -> () {
        /// The id of the show or hide request.
        id: ServiceRequestId,
        /// Not understood: 0.
        zero: u32,
    }
}

request! {
    /// `AppShowHideOp` (29343): ask another process to show or hide.
    ///
    /// - **Reply:** a status: 0 also for a process that does not exist, and -600 if the request can't be delivered.
    /// - **Samples:** 10. The operation is 7 in 6 and 2 in 4, and the targets are TextEdit (`0x2f02f`) and Calculator
    ///   (`0x33033`). All have a reply port, and the recordings have no `rep` for them.
    ///
    /// The target takes the request with [`DequeueHideOrShowServiceReq`]. On Big Sur one request waits for each process, and
    /// a newer one replaces it.
    #[derive(Copy)]
    AppShowHideOp = 29343 -> () {
        /// The operation: 2 hides the process, 3 and 7 show it, 4 hides the others and 6 shows all, as 3 does for psn 0:0. 5
        /// and any other number do nothing and are answered with 0.
        op: u32,
        /// The target process.
        psn: ProcessSerialNumber,
    }
}

request! {
    /// `DequeueHideOrShowServiceReq` (29448): take the next show or hide request for this process.
    ///
    /// - **Reply:** [`DequeueHideOrShowServiceReqReply`](super::DequeueHideOrShowServiceReqReply).
    /// - **Samples:** 10. The operation is 3 in 6 and 2 in 4, where [`AppShowHideOp`] had 7 and 2.
    DequeueHideOrShowServiceReq = 29448 -> DequeueHideOrShowServiceReqReply
}
