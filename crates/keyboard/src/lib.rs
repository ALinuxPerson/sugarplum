//! Which Mac key a Linux key is, which modifier it holds, and what it types.
//!
//! - [`Key`] is the Mac key of a Linux evdev key, with its modifier and its characters on a US layout.
//! - [`KeyTranslation`] keeps the session's keyboard layout and pending dead key, and makes the [`KeyCharacters`] of a key
//!   event with the rules of Big Sur's WindowServer.
//! - [`uchr`] reads the keyboard layouts themselves, as `UCKeyTranslate` does.
//!
//! The codes, flags and keyboard types are those of [`sugarplum_models::input`]. This crate does no I/O and knows nothing of
//! the messages that carry layouts and key events.

#![forbid(unsafe_code)]

mod keymap;
mod translation;
pub mod uchr;

pub use keymap::Key;
pub use translation::{KeyCharacters, KeyContents, KeyTranslation};
