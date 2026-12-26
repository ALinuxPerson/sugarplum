//! Apple's data formats that messages of more than one routine module carry, as opposed to the messages themselves.
//!
//! - [`plist`]: [`plist::Plist`], the bytes of a binary property list.
//! - [`region`]: the serialized region format and a typed [`region::Region`].
//!
//! A format that only one routine module uses is in that module: [`connection::event_stream`](crate::connection::event_stream)
//! and [`session::display_state`](crate::session::display_state). Move it here when a second one needs it.
//!
//! Outside their tests, these modules use nothing else of this crate. Keep it that way: a routine module may use a format,
//! and never the other way round.

pub mod plist;
pub mod region;
