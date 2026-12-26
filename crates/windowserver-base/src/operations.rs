//! What a client can ask the server to do, by subject. The caller has checked that the client may.
//!
//! A method that takes an [`Outgoing`](crate::Outgoing) notes in it what happened, and whether the screen changed.
//!
//! Not everything is here: handlers call [`Scene`](crate::scene::Scene) directly for some changes of a window that nobody is told
//! of, such as of its surfaces, opacity or transforms.

mod background;
mod connections;
mod frames;
mod key_focus;
mod menu_bar;
mod ordering;
mod screen;
mod spaces;
mod windows;

pub use screen::DockPlace;
