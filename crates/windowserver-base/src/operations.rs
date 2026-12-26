//! What a client can ask the server to do, by subject. The caller has checked that the client may.
//!
//! A method that takes an [`Outgoing`](crate::Outgoing) notes in it what happened, and whether the screen changed.

mod appearance;
mod frames;
mod menu_bar;
mod ordering;
mod screen;
mod spaces;
mod surfaces;
mod windows;

pub use screen::DockPlace;
