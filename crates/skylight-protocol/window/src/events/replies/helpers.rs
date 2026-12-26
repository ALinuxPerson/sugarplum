//! The property list of the routing records.

use sugarplum_skylight_protocol_base::formats::plist::{Dictionary, Plist, Value};

use super::FoundWindow;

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
