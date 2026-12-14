//! Bindings to the Darwin system runtime, one module per framework.
//!
//! Every Darwin call SkyLight makes goes through here, so the rest of SkyLight
//! can forbid `unsafe`. Symbols that may not be loaded yet are resolved on first
//! use and report [`Unavailable`] instead of being linked.

#![allow(unsafe_code)]

#[cfg(target_os = "macos")]
mod late;

#[cfg(target_os = "macos")]
pub mod appkit;
#[cfg(target_os = "macos")]
pub mod cf;
#[cfg(target_os = "macos")]
pub mod coregraphics;
#[cfg(target_os = "macos")]
pub mod darwin;
#[cfg(target_os = "macos")]
pub mod hitoolbox;
#[cfg(target_os = "macos")]
pub mod launchservices;
#[cfg(target_os = "macos")]
pub mod quartzcore;
#[cfg(target_os = "macos")]
pub mod shm;

#[cfg(target_os = "macos")]
pub use late::Unavailable;
