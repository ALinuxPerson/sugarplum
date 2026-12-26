//! What states the number of words in a routine's reply, and the window replies that have no type of their own.

use sugarplum_models::WindowId;
use sugarplum_skylight_protocol_base::formats::plist::{Dictionary, Plist, Value};
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::FoundWindow;

macro_rules! words_routines {
    ($($routine:ty = $words:literal),* $(,)?) => {
        $(impl WordsRoutine for $routine {
            const REPLY_WORDS: usize = $words;
        })*
    };
}

pub(super) use words_routines;

/// The reply that is a list of windows out of line, and the list's length in bytes.
pub(super) fn window_ids_reply<R: RequestMessage>(windows: &[WindowId]) -> Vec<u8> {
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

/// The reply plist of [`WindowRoutingRecordsForScreenLocation`](crate::WindowRoutingRecordsForScreenLocation): the window
/// and one record of who gets the event, its owner with the point in the window's coordinates. The server puts more records
/// before that one for the parts of a window that another process draws, which no recording has; `Context ID` is 0 for the
/// owner's.
#[must_use]
pub fn routing_records(found: &FoundWindow) -> Plist {
    let dictionary = |entries: Vec<(&str, Value)>| -> Value {
        Value::from(entries.into_iter().collect::<Dictionary>())
    };
    let location = dictionary(vec![
        ("X", Value::from(f64::from(found.point.x))),
        ("Y", Value::from(f64::from(found.point.y))),
    ]);
    let owner = dictionary(vec![
        ("Location", location),
        ("Context ID", Value::from(0_u32)),
        ("Connection ID", Value::from(found.owner.0)),
    ]);
    Plist::write(&dictionary(vec![
        ("Routing Records", Value::from(vec![owner])),
        ("WindowID", Value::from(found.wid.0)),
    ]))
}

/// The most rectangles, and the most displays, one reply to [`GetWindowSnappingRects2`](crate::GetWindowSnappingRects2) has:
/// the stub's arrays end there.
pub const MAX_SNAPPING_RECTS: usize = 0x400;

/// The size of the window state page `CreateWindow`'s reply names.
pub const WINDOW_STATE_PAGE_SIZE: u32 = 0x28;
