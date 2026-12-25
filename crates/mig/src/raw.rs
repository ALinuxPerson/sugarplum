//! The parts of a message body that more than one module lays out.

use sugarplum_models::DesktopRect;
use zerocopy::little_endian::F64;

/// A rectangle as four doubles: x, y, the width and the height.
pub(crate) fn double_rect(rect: DesktopRect) -> [F64; 4] {
    [
        rect.origin.x.into(),
        rect.origin.y.into(),
        rect.size.width.into(),
        rect.size.height.into(),
    ]
    .map(F64::new)
}
