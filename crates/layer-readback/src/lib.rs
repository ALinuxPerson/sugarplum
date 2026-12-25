//! Software readback of the `CAContext` layers of an app that runs on Apple's SkyLight.
//!
//! Under Apple's SkyLight an app's windows live in WindowServer over Mach, but its pixels do not: Apple's QuartzCore
//! sends layer trees to `com.apple.CARenderServer`, which this project does not provide. Two SkyLight calls are taken
//! over on the client side, as the Rust overlay's `SLSCreateLayerContext` and `SLSSetWindowLayerContext` do, and the
//! layers are drawn with `renderInContext:` into the window's shared buffer, which a **presenter** connection tells
//! the compositor about (`ClientMessage::Present`, then `Flush`). Nothing else of SkyLight is replaced: the
//! connection, windows, ordering and events stay Apple's, over Mach.
//!
//! [`create_layer_context`] and [`set_window_layer_context`] have the ABIs of the two replaced symbols. Six more calls are
//! watched: Apple's function runs first, and the library hears of the call if it succeeded. `interposed.txt` lists them all,
//! with the reason for each.
//!
//! # Surfaces
//!
//! Dock draws its windows in **surfaces**: layers of a window that each show a `CAContext` within their own bounds.
//! WindowServer keeps them, and the library keeps a copy of what it needs to draw them: the bounds, order and context of
//! each. A surface names its context by the number that [`create_layer_context`] gave it.
//!
//! # Size and scale
//!
//! The buffer of a window without surfaces follows the `CAContext`'s root layer (its bounds in points and `contentsScale`),
//! which AppKit sets from the window's frame and backing scale when it hosts the content view. A window made at 0x0 and
//! shaped later is covered: the buffer is sized at each frame. For a window with surfaces the library asks SkyLight for the
//! bounds and the resolution, because neither a surface nor all of them together have to be as large as their window.
//!
//! # Threads
//!
//! The readback runs on the app's **main queue** and publishes a frame only when the pixels changed. A window belongs to one
//! of two schedules at a time:
//!
//! - **The tick** draws the windows with a context and no surface that is shown, every [`ACTIVE_TICK`] while a window's
//!   pixels changed in the last [`ACTIVE_FOR`] and every [`IDLE_TICK`] otherwise. It has no other trigger, because the flush
//!   calls that would trigger it go to WindowServer over Mach inside Apple's SkyLight. It stops when no such window is left.
//! - **The surface pass** draws the windows with a surface that is shown. A run-loop observer schedules it when the app is
//!   about to wait, 16 ms after the last pass while pixels change and up to a second after it when nothing does. A change to
//!   a surface, and an event the app takes, bring it back to 16 ms. While a window changes, it is drawn without the shadows
//!   of its layers, which cost more than everything else, and once with them when it stops.
//!
//! The main queue never waits for the compositor. A **writer thread** (started off the main queue, by a dispatch
//! block) owns the socket: it connects, reconnects (at most once per [`presenter::RECONNECT_INTERVAL`]), sends the
//! frames the two schedules queued and writes nothing else; one **reader thread** per connection takes what the compositor
//! says (the display, frame acknowledgements, [`WindowGone`](sugarplum_protocol::ServerMessage::WindowGone)). The
//! main queue only locks short critical sections and hands frames to the writer through a bounded queue in which a newer
//! frame of a window replaces an unsent older one.
//!
//! # Windows that go
//!
//! The library cannot see a window close: that goes over Mach, inside Apple's SkyLight. The compositor says so: when a
//! window of a Mach connection is released or its connection goes away, it sends the process's presenter
//! `WindowGone`, and answers a `Flush` for a window it does not have the same way. The library then drops the window's
//! entry, releases its retained `CAContext`s outside any lock, and forgets what it had sent and what was acknowledged.
//!
//! # Buffers, generations and frames
//!
//! A window's buffer generation and frame counter only ever increase for the life of the entry, also across a new
//! `CAContext` for the same window (which discards the bitmap) and a rebuilt bitmap, so an acknowledgement of an old
//! buffer cannot satisfy a new one, and the compositor, which remaps a window's file when the size or generation of a
//! frame changes, always remaps a new file. (They are `u32` and wrap after 2^32 buffers or frames, which at the
//! fastest tick is more than six years of continuous change.)
//!
//! # SIGPIPE
//!
//! The socket has `SO_NOSIGPIPE` set explicitly, so a write to a compositor that went away fails with `EPIPE` instead
//! of killing the app. (On macOS, `UnixStream::connect` sets it already; that was observed on macOS only.) Whether
//! **Darling** honours the option is not verified and is to be checked on the VM; a refused `setsockopt` is only
//! logged at `debug`.
//!
//! # State
//!
//! The interposed C functions carry no context pointer, so the library keeps one process-wide
//! `Library` behind a `OnceLock`; everything else (the window table, the queue, the presenter) is plain values that
//! the unit tests build themselves.

#![cfg(target_os = "macos")]

mod bitmap;
mod outbox;
mod pacing;
pub mod present;
pub mod presenter;
mod readback;
mod surfaces;
pub mod table;

use std::time::Duration;

pub use readback::{create_layer_context, set_window_layer_context};

/// The readback interval while any window's pixels changed in the last [`ACTIVE_FOR`].
pub const ACTIVE_TICK: Duration = Duration::from_millis(50);

/// The readback interval while no window's pixels changed in the last [`ACTIVE_FOR`].
pub const IDLE_TICK: Duration = Duration::from_millis(250);

/// How long after its pixels last changed a window keeps the tick at [`ACTIVE_TICK`].
pub const ACTIVE_FOR: Duration = Duration::from_secs(1);

/// What Apple's `SLSCreateLayerContext` and `SLSSetWindowLayerContext` return for an argument they refuse: a null
/// context, or null out pointers.
///
/// For `SLSCreateLayerContext` this is also the answer to the probe `CGSCreateLayerContext(0x21cef90, NULL, NULL)`:
/// QuartzCore asks it whether it can reach the render server, which it can if the call answers with the probe's own
/// connection id. Apple's does (it returns its `cid` argument for that one value); the replacement fails it on purpose,
/// so that QuartzCore keeps its context local.
pub const FAILURE: i32 = 1000;

/// The C ABI of the library, for the C shim in `overlays/src/layer_readback.c`: the replacements for
/// `SLSCreateLayerContext` and `SLSSetWindowLayerContext`, which the shim lists in its `__DATA,__interpose` section, and what
/// the shim's own replacements call once Apple's function has succeeded.
#[allow(
    unsafe_code,
    reason = "exporting an unmangled C symbol is unsafe, and the C callers pass raw pointers"
)]
mod abi {
    use std::ffi::c_void;

    use sugarplum_sys::darwin::Rect;

    use crate::surfaces;

    /// `int SLSCreateLayerContext(int cid, uint32_t *context_id, mach_port_t *port)`.
    ///
    /// # Safety
    /// Both pointers must be null or valid for a `u32` write, as for the SkyLight call this replaces. They are only
    /// written.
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

    /// `SLSAddSurface` added the surface `sid`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sugarplum_layer_readback_surface_added(cid: u32, wid: u32, sid: u32) {
        surfaces::surface_added(cid, wid, sid);
    }

    /// `SLSRemoveSurface` removed the surface `sid`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sugarplum_layer_readback_surface_removed(wid: u32, sid: u32) {
        surfaces::surface_removed(wid, sid);
    }

    /// `SLSSetSurfaceBounds` set the bounds of the surface `sid`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sugarplum_layer_readback_surface_moved(wid: u32, sid: u32, bounds: Rect) {
        surfaces::surface_moved(wid, sid, bounds);
    }

    /// `SLSBindSurface` bound the surface `sid` to the thing `id` of this `kind`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sugarplum_layer_readback_surface_bound(
        wid: u32,
        sid: u32,
        kind: i32,
        id: u32,
    ) {
        surfaces::surface_bound(wid, sid, kind, id);
    }

    /// `SLSOrderSurface` ordered the surface `sid`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sugarplum_layer_readback_surface_ordered(
        wid: u32,
        sid: u32,
        place: i32,
        relative: u32,
    ) {
        surfaces::surface_ordered(wid, sid, place, relative);
    }

    /// `SLEventCreateNextEvent` returned an event.
    #[unsafe(no_mangle)]
    pub extern "C" fn sugarplum_layer_readback_event_taken() {
        surfaces::event_taken();
    }
}
