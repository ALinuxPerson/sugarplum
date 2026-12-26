//! What the session is like for every client: its theme, its devices and what the server can do.

mod replies;
mod requests;

pub use replies::*;
pub use requests::*;

#[cfg(test)]
mod tests;
