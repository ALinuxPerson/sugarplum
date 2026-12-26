//! The property list that names a display.

use sugarplum_models::DisplayUuid;
use sugarplum_skylight_protocol_base::formats::plist::{Plist, Value};

/// The reply plist of [`CopyActiveMenuBarDisplayIdentifier`](crate::CopyActiveMenuBarDisplayIdentifier): a display's
/// UUID as text.
#[must_use]
pub fn display_identifier(display: DisplayUuid) -> Plist {
    Plist::write(&Value::from(display.to_string()))
}
