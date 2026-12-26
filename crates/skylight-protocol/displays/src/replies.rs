//! The replies to the requests about the displays.

mod helpers;
mod impls;

use sugarplum_skylight_protocol_base::reply;

use super::{AcceleratorForDisplayNumber, AcceleratorId, ServiceForDisplayNumber};

pub use helpers::*;

reply! {
    /// The reply to [`ServiceForDisplayNumber`]: that there is no service.
    ///
    /// - **Layout:** 40 bytes, complex: one port (`COPY_SEND`), null here, and no body.
    ServiceForDisplayNumberReply for ServiceForDisplayNumber, 40 bytes
    fixed ports { NULL: CopySend }
}

reply! {
    /// The reply to [`AcceleratorForDisplayNumber`](super::AcceleratorForDisplayNumber): that there is no accelerator.
    ///
    /// - **Layout:** 52 bytes, complex: one null port (`COPY_SEND`), then the accelerator's id. There is no status.
    AcceleratorForDisplayNumberReply for AcceleratorForDisplayNumber, 52 bytes
    fixed ports { NULL: CopySend }
    body {
        /// The accelerator's own number, not the request's unit: for a framebuffer without a GPU both come from one counter,
        /// so they are equal in every sample.
        id: AcceleratorId,
    }
}
