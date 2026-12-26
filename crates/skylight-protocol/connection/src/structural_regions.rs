//! Structural regions: the hit-test and tracking areas clients add to their windows, and the ids they reserve for them.

mod replies;
mod requests;

pub use replies::*;
pub use requests::*;

#[cfg(test)]
mod tests;
