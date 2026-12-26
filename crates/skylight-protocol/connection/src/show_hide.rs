//! Show and hide requests between processes.

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::wire;

pub use replies::*;
pub use requests::*;

/// The number the server gives a show or hide request, by which the client that carried it out completes it
/// ([`CompleteServiceReq`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServiceRequestId(pub u32);

wire!(newtype Field: ServiceRequestId);
