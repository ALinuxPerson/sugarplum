//! Software readback of the `CAContext` layers of an app that runs on Apple's SkyLight.
//!
//! Under Apple's SkyLight an app's windows live in WindowServer over Mach, but its pixels do not: Apple's QuartzCore
//! sends layer trees to `com.apple.CARenderServer`, which this project does not provide. Two SkyLight calls are taken
//! over on the client side, as the Rust overlay's `SLSCreateLayerContext` and `SLSSetWindowLayerContext` do, and the
//! layers are drawn with `renderInContext:` into the window's shared buffer, which a **presenter** connection tells
//! the compositor about (`ClientMessage::Present`, then `Flush`). Nothing else of SkyLight is replaced: the
//! connection, windows, ordering and events stay Apple's, over Mach.
//!
//! [`create_layer_context`] and [`set_window_layer_context`] have the ABIs of the two interposed symbols, see
//! `exports.txt` for the list and the reason for each.
//!
//! Size and scale: the buffer follows the `CAContext`'s root layer (its bounds in points and `contentsScale`), which
//! AppKit sets from the window's frame and backing scale when it hosts the content view. A window made at 0x0 and
//! shaped later is covered: the buffer is sized at each frame.
//!
//! The readback runs on the main queue every [`TICK_MS`] milliseconds while any window has a layer context, and
//! publishes a frame only when the pixels changed. It has no other trigger, because the flush calls that would
//! trigger it go to WindowServer over Mach inside Apple's SkyLight.

#![cfg(target_os = "macos")]
#![allow(unsafe_code)]

mod link;
pub mod present;
mod readback;

pub use readback::{create_layer_context, set_window_layer_context};

/// The readback interval.
pub const TICK_MS: u64 = 50;

/// The probe `CGSCreateLayerContext(0x21cef90, NULL, NULL)`: QuartzCore asks it whether it can reach the render server,
/// which it can if the call answers with the probe's own connection id. It must fail here, so that QuartzCore keeps
/// its context local.
pub const FAILURE: i32 = 1000;

/// The C ABI of the library: the replacements for `SLSCreateLayerContext` and `SLSSetWindowLayerContext`, which the
/// C shim in `overlays/src/layer_readback.c` lists in its `__DATA,__interpose` section.
mod abi {
    use std::ffi::c_void;

    /// `int SLSCreateLayerContext(int cid, uint32_t *context_id, mach_port_t *port)`.
    ///
    /// # Safety
    /// Both pointers must be null or valid for a `u32` write, as for the SkyLight call this replaces.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sugarplum_layer_readback_create(
        cid: u32,
        context_id: *mut u32,
        port: *mut u32,
    ) -> i32 {
        // SAFETY: the caller's contract is that of the replaced call.
        unsafe { super::create_layer_context(cid, context_id, port) }
    }

    /// `int SLSSetWindowLayerContext(int cid, uint32_t wid, CAContext *context)`.
    ///
    /// # Safety
    /// `context` must be null or a live `CAContext`, as for the SkyLight call this replaces.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sugarplum_layer_readback_set_window(
        cid: u32,
        wid: u32,
        context: *mut c_void,
    ) -> i32 {
        // SAFETY: the caller's contract is that of the replaced call.
        unsafe { super::set_window_layer_context(cid, wid, context) }
    }
}
