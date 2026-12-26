//! Bindings to the Darwin system runtime, one module per framework.
//!
//! The Darwin calls of the other crates go through here, so that they need little
//! or no `unsafe`. Symbols that may not be loaded yet are resolved on first use
//! and report [`Unavailable`] instead of being linked.
//!
//! The framework modules are behind the `frameworks` feature. [`mach`] and
//! [`launch_services`] are not, and link nothing but libSystem.

#![allow(
    unsafe_code,
    reason = "this crate makes the calls to Darwin's C functions, so that the other crates need not"
)]

#[cfg(target_os = "macos")]
mod late;

#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod cf;
#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod coregraphics;
#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod darwin;
#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod hitoolbox;
#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod quartzcore;
#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod shm;
#[cfg(all(target_os = "macos", feature = "frameworks"))]
pub mod skylight;

#[cfg(target_os = "macos")]
pub mod launch_services;
#[cfg(target_os = "macos")]
pub mod mach;
#[cfg(target_os = "macos")]
pub use late::Unavailable;
