//! The replies to the requests about a connection's windows.

mod helpers;
mod impls;

use sugarplum_models::WindowId;

pub use helpers::*;

/// The reply to [`GetWindowListWithTags`](super::GetWindowListWithTags): the windows that match.
///
/// - **Layout:** 44 bytes and 4 for each window: a status that is always 0, the number of windows, their ids inline and
///   the number again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetWindowListWithTagsReply {
    /// The windows, front to back: at most [`MAX_LISTED_WINDOWS`].
    pub windows: Vec<WindowId>,
}
