//! What the session is like for every client: its theme, its devices and what the server can do.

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

#[cfg(test)]
mod tests;
