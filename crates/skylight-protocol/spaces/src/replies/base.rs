//! The replies about Spaces that have no type of their own.

use sugarplum_models::{DisplayUuid, SpaceId, SpaceType};
use sugarplum_skylight_protocol_base::formats::plist::{Dictionary, Plist, Value};
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::replies::WordsReply;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use crate::replies::ManagedSpace;
use crate::requests::{ManagedDisplayGetCurrentSpace, SpaceCopyName, SpaceGetType};

/// The most bytes of a name in the reply to [`SpaceCopyName`], with its NUL.
const MAX_SPACE_NAME: usize = 0x400;

/// The reply to [`SpaceCopyName`]: the Space's name.
///
/// - **Layout:** 44 bytes and the name with its NUL, padded to four: a status of 0 and the name as an inline string.
/// - **Samples:** 22, each of 48 bytes for an empty name.
///
/// A name too long for the server's buffer (0x400 bytes with the NUL) is cut.
#[must_use]
pub fn space_name_reply(name: &str) -> Vec<u8> {
    MessageBuilder::reply_to(SpaceCopyName::ID)
        .ndr()
        .value(sugarplum_models::ReturnCode::SUCCESS.0)
        .string(&name[..name.floor_char_boundary(MAX_SPACE_NAME - 1)])
        .build()
}

/// The reply to [`SpaceGetType`]: the Space's type.
///
/// - **Layout:** 40 bytes: a status of 0 and the type.
#[must_use]
pub fn space_type_reply(kind: SpaceType) -> Vec<u8> {
    let kind = i32::from(kind).cast_unsigned();
    ReplyMessage::encode(&WordsReply::<SpaceGetType, 1>::new([kind]))
}

/// The reply to [`ManagedDisplayGetCurrentSpace`]: the Space the display shows.
///
/// - **Layout:** 44 bytes: a status of 0 and the Space.
#[must_use]
pub fn current_space_reply(space: SpaceId) -> Vec<u8> {
    let words = [space.0 as u32, (space.0 >> 32) as u32];
    ReplyMessage::encode(&WordsReply::<ManagedDisplayGetCurrentSpace, 2>::new(words))
}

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
