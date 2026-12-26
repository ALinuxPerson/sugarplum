//! The replies to the requests about notifications.

mod impls;

use sugarplum_models::ReturnCode;

use super::ProcessNotificationMask;

/// The reply to [`SetNotifications`](super::SetNotifications): the connection's new word.
///
/// - **Layout:** 40 bytes: the status and the word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetNotificationsReply {
    /// The status, 0 or an `OSStatus`.
    pub status: ReturnCode,
    /// The connection's word after the request.
    pub word: ProcessNotificationMask,
}
