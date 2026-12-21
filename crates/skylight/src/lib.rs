//! SkyLight client-side implementation.
//!
//! Its state lives in one [`SkyLight`] value.

#![forbid(unsafe_code)]

#[cfg(any(target_os = "macos", test))]
mod client;
pub mod display;
/// The queue behind the native event port.
pub mod event_queue;
pub mod space;
/// The operations of SkyLight's open transactions.
#[cfg(any(target_os = "macos", test))]
pub mod transaction;

#[cfg(target_os = "macos")]
pub mod bitmap;

#[cfg(target_os = "macos")]
pub mod surface;

#[cfg(target_os = "macos")]
pub mod window;

#[cfg(target_os = "macos")]
pub mod keymap;

#[cfg(target_os = "macos")]
pub mod input;

#[cfg(target_os = "macos")]
pub mod keyboard;

#[cfg(target_os = "macos")]
pub mod event;

#[cfg(target_os = "macos")]
mod appkit;

#[cfg(target_os = "macos")]
pub mod process;

#[cfg(target_os = "macos")]
pub mod runtime;

#[cfg(target_os = "macos")]
mod skylight;

#[cfg(target_os = "macos")]
pub use appkit::set_current_front;
#[cfg(target_os = "macos")]
pub use skylight::SkyLight;

/// Lock, ignoring poisoning: no critical section here leaves its data half updated.
#[cfg(any(target_os = "macos", test))]
fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}
