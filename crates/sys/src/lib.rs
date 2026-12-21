//! Bindings to the Darwin system runtime, one module per framework.
//!
//! Every Darwin call SkyLight makes goes through here, so the rest of SkyLight
//! can forbid `unsafe`. Symbols that may not be loaded yet are resolved on first
//! use and report [`Unavailable`] instead of being linked.
//!
//! The framework modules are behind the `frameworks` feature. [`mach`] is
//! not, and links nothing but libSystem.

#![allow(unsafe_code)]

#[cfg(all(target_os = "macos", feature = "frameworks"))]
mod late;

#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod appkit;
#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod cf;
#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod coregraphics;
#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod darwin;
#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod hitoolbox;
#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod launchservices;
#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod quartzcore;
#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod shm;

#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub use late::Unavailable;
#[cfg(target_os = "macos")]
pub mod mach;
