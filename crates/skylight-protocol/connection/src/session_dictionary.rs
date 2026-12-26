//! The session's description for a client.

mod replies;
mod requests;

pub use replies::*;
pub use requests::*;

/// The user the server runs as, which the session dictionary names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionUser {
    /// The primary group id.
    pub gid: u32,
    /// The login name.
    pub short_name: String,
    /// The full name, or empty.
    pub long_name: String,
}
