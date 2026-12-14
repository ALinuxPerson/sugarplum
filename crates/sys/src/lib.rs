//! Bindings to the Darwin system runtime, one module per framework.
//!
//! Every Darwin call SkyLight makes goes through here, so the rest of SkyLight
//! can forbid `unsafe`. Symbols that may not be loaded yet are resolved on first
//! use and report [`Unavailable`] instead of being linked.

#![allow(unsafe_code)]
#![warn(
    missing_docs,
    unsafe_op_in_unsafe_fn,
    rustdoc::broken_intra_doc_links,
    clippy::missing_const_for_fn,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::missing_safety_doc,
    clippy::mod_module_files,
    clippy::multiple_unsafe_ops_per_block,
    clippy::undocumented_unsafe_blocks
)]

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
#[cfg(target_os = "macos")]
pub use objc2::rc::Retained;
