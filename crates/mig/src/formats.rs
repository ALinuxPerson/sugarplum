//! Apple's data formats that messages carry, as opposed to the messages themselves.
//!
//! - [`event_stream`]: the event stream `GetPortStreamOutofline` returns (events and notifications as typed records).
//! - [`plist`]: [`plist::Plist`], the bytes of a binary property list.
//! - [`region`]: the serialized region format and a typed [`region::Region`].
//!
//! Outside their tests, these modules use nothing else of this crate. Keep it that way: a routine module may use a format,
//! and never the other way round.

pub mod event_stream;
pub mod plist;
pub mod region;
