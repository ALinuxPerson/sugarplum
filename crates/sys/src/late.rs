//! Late-bound symbols, so SkyLight loads before the frameworks it calls.

use std::ffi::{CStr, c_void};
use std::ptr::NonNull;

/// A Darwin symbol that no loaded library exports.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("Darwin symbol {0:?} is not loaded")]
pub struct Unavailable(pub &'static CStr);

/// Look up a symbol in every loaded library.
pub(crate) fn symbol(name: &'static CStr) -> Result<NonNull<c_void>, Unavailable> {
    // SAFETY: `name` is NUL-terminated, and looking a symbol up has no other requirement.
    let address = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    NonNull::new(address).ok_or(Unavailable(name))
}

/// Define a function that resolves and caches a late-bound symbol.
///
/// Only a successful lookup is cached: a framework may load later. The type at
/// the call site is the symbol's ABI and must match the Big Sur export.
macro_rules! late_bound {
    ($($name:ident = $symbol:literal: $ty:ty;)*) => {
        $(
            fn $name() -> Result<$ty, $crate::Unavailable> {
                static CACHE: std::sync::OnceLock<$ty> = std::sync::OnceLock::new();
                if let Some(function) = CACHE.get() {
                    return Ok(*function);
                }
                let address = $crate::late::symbol($symbol)?;
                // SAFETY: the declaration gives the signature of this export.
                let function = unsafe {
                    std::mem::transmute::<*mut std::ffi::c_void, $ty>(address.as_ptr())
                };
                Ok(*CACHE.get_or_init(|| function))
            }
        )*
    };
}

pub(crate) use late_bound;
