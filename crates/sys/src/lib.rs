//! Bindings to the Darwin system runtime.

#[cfg(target_os = "macos")]
pub mod xpc;

#[cfg(target_os = "macos")]
pub mod cf;

#[cfg(target_os = "macos")]
pub mod darwin;

#[cfg(target_os = "macos")]
pub mod objc;
