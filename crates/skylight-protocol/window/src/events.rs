//! Which window an event is for, and which events a window gets.

mod replies;
mod requests;

pub use replies::*;
pub use requests::*;

#[cfg(test)]
mod tests;
