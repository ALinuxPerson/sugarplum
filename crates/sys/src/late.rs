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

/// Resolve an exported pointer constant once, retrying after missing or nil values.
/// The declaring module must only name process-lifetime pointer constants.
macro_rules! late_constant {
    ($($name:ident = $symbol:literal;)*) => {
        $(
            fn $name() -> Result<$crate::darwin::Raw, $crate::Unavailable> {
                static CACHE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
                if let Some(address) = CACHE.get() {
                    return Ok(std::ptr::with_exposed_provenance_mut(*address));
                }
                let slot = $crate::late::symbol($symbol)?.cast::<$crate::darwin::Raw>();
                // SAFETY: each declaration names an exported pointer-sized constant.
                let value = unsafe { slot.as_ptr().read() };
                if value.is_null() {
                    return Err($crate::Unavailable($symbol));
                }
                CACHE.get_or_init(|| value.expose_provenance());
                Ok(value)
            }
        )*
    };
}

pub(crate) use late_constant;

#[cfg(test)]
mod tests {
    use super::Unavailable;

    late_constant! {
        common_modes = c"kCFRunLoopCommonModes";
        missing = c"sugarplum_missing_test_constant";
    }

    #[test]
    fn pointer_constants_return_the_value_on_first_and_cached_lookups() {
        // SAFETY: CoreFoundation initializes this exported constant before use.
        let mode = unsafe { objc2_core_foundation::kCFRunLoopCommonModes }.expect("common modes");
        let expected = std::ptr::from_ref(mode).cast_mut().cast();
        for _ in 0..2 {
            assert_eq!(common_modes(), Ok(expected));
            assert_eq!(
                missing(),
                Err(Unavailable(c"sugarplum_missing_test_constant"))
            );
        }
    }
}
