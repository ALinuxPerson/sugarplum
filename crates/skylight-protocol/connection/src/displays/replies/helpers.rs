//! The property list that describes a display.

use sugarplum_models::{DisplayId, DisplayUuid, PixelSize};
use sugarplum_skylight_protocol_base::formats::plist::{Dictionary, Plist, Value};
use sugarplum_skylight_protocol_session::display_state::{ModelNumber, VendorNumber};

/// The reply plist of [`CopyDisplayInfoDictionary`](crate::CopyDisplayInfoDictionary): a dictionary with keys
/// and value types of the recorded one, for a display that is neither an AirPlay nor a virtual one.
///
/// Left out are the recorded keys that describe an IOKit display (its paths, flags and product names), `tinf` and `tovr`, which
/// are not understood, and `display-icon`.
#[must_use]
pub fn display_info_dictionary(
    display: DisplayId,
    uuid: DisplayUuid,
    pixel_size: PixelSize,
    vendor: VendorNumber,
    model: ModelNumber,
) -> Plist {
    let entries: Dictionary = [
        ("kCGDisplayID", Value::from(display.0)),
        ("kCGDisplayUUID", Value::from(uuid.to_string())),
        ("kCGDisplayPixelWidth", Value::from(pixel_size.width)),
        ("kCGDisplayPixelHeight", Value::from(pixel_size.height)),
        ("kCGDisplayIsAirPlay", Value::from(false)),
        ("kCGDisplayIsVirtualDevice", Value::from(false)),
        ("DisplayVendorID", Value::from(vendor.0)),
        ("DisplayProductID", Value::from(model.0)),
    ]
    .into_iter()
    .collect();
    Plist::write(&Value::from(entries))
}
