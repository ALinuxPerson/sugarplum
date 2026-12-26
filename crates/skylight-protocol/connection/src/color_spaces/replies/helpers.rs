//! The recorded color spaces.

use sugarplum_models::ColorSpaceId;
use sugarplum_skylight_protocol_base::formats::plist::Plist;

use crate::color_spaces::SerializedColorSpace;

/// The recorded `CopyColorSpace` replies: the plist of `0x7ba06ee3` (3834 bytes) and of `0xdf7d28d9` (61 bytes), from
/// the Big Sur reference VM. Recorded constants; the identifiers are `CGColorSpaceGetIdentifier` values.
#[must_use]
pub const fn recorded_color_space(id: ColorSpaceId) -> Option<SerializedColorSpace> {
    let plist = match id.0 {
        0x7ba0_6ee3 => {
            Plist::from_static(include_bytes!("../../recorded/color-space-7ba06ee3.plist"))
        }
        0xdf7d_28d9 => {
            Plist::from_static(include_bytes!("../../recorded/color-space-df7d28d9.plist"))
        }
        _ => return None,
    };
    Some(SerializedColorSpace(plist))
}

/// The color space identifiers of the recording, in the order of the table above.
pub const RECORDED_COLOR_SPACES: [ColorSpaceId; 2] =
    [ColorSpaceId(0x7ba0_6ee3), ColorSpaceId(0xdf7d_28d9)];
