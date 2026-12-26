//! The property lists of the replies about Spaces, and the limit of a name.

use sugarplum_models::DisplayUuid;
use sugarplum_skylight_protocol_base::formats::plist::{Dictionary, Plist, Value};

use crate::replies::ManagedSpace;

/// The most bytes of a name in a [`SpaceCopyNameReply`](crate::SpaceCopyNameReply), with its NUL.
pub(super) const MAX_SPACE_NAME: usize = 0x400;

/// The reply plist of [`CopyManagedDisplaySpaces`](crate::CopyManagedDisplaySpaces): one display with the Space it
/// shows and the Spaces it can switch to. The keys and types are the recording's; a dictionary has no order a reader may
/// rely on.
#[must_use]
pub fn managed_displays(
    display: DisplayUuid,
    current: ManagedSpace,
    spaces: &[ManagedSpace],
) -> Plist {
    let dictionary = |entries: Vec<(&str, Value)>| -> Value {
        Value::from(entries.into_iter().collect::<Dictionary>())
    };
    let space = |space: &ManagedSpace| {
        let uuid = space.uuid.map(|uuid| uuid.to_string());
        dictionary(vec![
            ("id64", Value::from(space.id.0)),
            ("ManagedSpaceID", Value::from(space.id.0)),
            // The number of the workspace the Space is made of, which is the Space's own in every sample.
            ("wsid", Value::from(space.id.0)),
            ("type", Value::from(i32::from(space.kind))),
            ("uuid", Value::from(uuid.unwrap_or_default())),
        ])
    };
    let display = dictionary(vec![
        ("Current Space", space(&current)),
        (
            "Spaces",
            Value::from(spaces.iter().map(space).collect::<Vec<_>>()),
        ),
        ("Display Identifier", Value::from(display.to_string())),
    ]);
    Plist::write(&Value::from(vec![display]))
}

/// The reply plist of [`CopyActiveMenuBarDisplayIdentifier`](crate::CopyActiveMenuBarDisplayIdentifier): a display's
/// UUID as text.
#[must_use]
pub fn display_identifier(display: DisplayUuid) -> Plist {
    Plist::write(&Value::from(display.to_string()))
}
