//! What the replies of several subjects are built with.

use sugarplum_models::WindowId;
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::routine::RequestMessage;

/// The reply that is a list of windows out of line, and the list's length in bytes.
pub(crate) fn window_ids_reply<R: RequestMessage>(windows: &[WindowId]) -> Vec<u8> {
    let bytes: Vec<u8> = windows
        .iter()
        .flat_map(|window| window.0.to_le_bytes())
        .collect();
    MessageBuilder::reply_to(R::ID)
        .region(&bytes)
        .ndr()
        .value(bytes.len() as u32)
        .build()
}
