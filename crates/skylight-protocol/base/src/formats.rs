//! Apple's data formats that messages of more than one group carry, as opposed to the messages themselves.
//!
//! - [`plist`]: [`plist::Plist`], the bytes of a binary property list.
//! - [`region`]: the serialized region format and a typed [`region::Region`].
//!
//! A format that only one group uses is in the crate of that group: `connection::event_stream` and
//! `displays::display_state`. Move it here when a second one needs it.
//!
//! These modules use nothing else of this crate. Keep it that way: a group may use a format, and never the other way
//! round.

pub mod plist;
pub mod region;
