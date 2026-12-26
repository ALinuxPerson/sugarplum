//! The replies to the questions about the menu bar's status items.

mod helpers;
mod impls;

use euclid::Length;
use sugarplum_models::Desktop;

pub use helpers::*;

/// The reply to [`SystemStatusBarGetWindowPreferredPosition`](super::SystemStatusBarGetWindowPreferredPosition): where
/// the item wants to be.
///
/// - **Layout:** 40 bytes: a status of 0 and the position as an `f32`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreferredPositionReply {
    /// How far from the right end of the bar the item wants to be, or `None` if it did not say: `f32::MAX`, in 8 of 13.
    pub position: Option<Length<f32, Desktop>>,
}
