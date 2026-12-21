//! The two replaced calls and the readback loop.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use std::time::Instant;

use sugarplum_models::{DisplayConfig, Pid, WindowId, paths};
use sugarplum_protocol::ClientMessage;
use sugarplum_skylight::bitmap::{Bitmap, Detail};
use sugarplum_sys::darwin::{self, Size};
use sugarplum_sys::quartzcore::CaContext;

use crate::link::Link;
use crate::present::{Sent, plan};
use crate::{FAILURE, TICK_MS};

thread_local! {
    /// Set while this thread draws a layer tree, so a call back into SkyLight does not draw again.
    static RENDERING: Cell<bool> = const { Cell::new(false) };
}

/// A window whose layers are read back.
struct Window {
    context: CaContext,
    bitmap: Option<Bitmap>,
    /// Changes when the buffer is replaced (a new size), as `Flush`'s generation says.
    generation: u32,
    frames: u32,
    /// The last frame sent, until the compositor takes it.
    sent: Option<Sent>,
}

#[derive(Default)]
struct State {
    windows: BTreeMap<WindowId, Window>,
    link: Option<Link>,
    ticking: bool,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static NEXT_CONTEXT: AtomicU32 = AtomicU32::new(1);

fn state() -> MutexGuard<'static, State> {
    STATE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

fn with_logging<T>(operation: impl FnOnce() -> T) -> T {
    static DISPATCH: OnceLock<tracing::Dispatch> = OnceLock::new();
    let dispatch = DISPATCH.get_or_init(|| {
        // Before the log opens, which would create the directory without the shared mode.
        let _ = paths::create_runtime_dirs(paths::runtime_dir().to_darling());
        sugarplum_logging::dispatch(paths::layer_readback_log(Pid::current()).as_ref())
    });
    // The library runs inside another app's process and must leave its subscriber alone.
    tracing::dispatcher::with_default(dispatch, operation)
}

/// `SLSCreateLayerContext`: with null out pointers (QuartzCore's probe) fail, so QuartzCore keeps its context local;
/// otherwise give the context an id and no port, as the Rust overlay does.
///
/// # Safety
///
/// `context_id` and `port` must each be null or valid for a `u32` write, which may hold the caller's own id.
pub unsafe fn create_layer_context(cid: u32, context_id: *mut u32, port: *mut u32) -> i32 {
    if context_id.is_null() || port.is_null() {
        if !context_id.is_null() {
            // SAFETY: non-null, so valid for a write by the caller's contract.
            unsafe { context_id.write(0) };
        }
        if !port.is_null() {
            // SAFETY: non-null, so valid for a write by the caller's contract.
            unsafe { port.write(0) };
        }
        with_logging(|| tracing::debug!(cid, "SLSCreateLayerContext probe refused"));
        return FAILURE;
    }
    // SAFETY: both pointers are non-null and the caller's.
    let incoming = unsafe { context_id.read() };
    let assigned = if incoming == 0 {
        NEXT_CONTEXT.fetch_add(1, Ordering::Relaxed)
    } else {
        incoming
    };
    // SAFETY: as above.
    unsafe { context_id.write(assigned) };
    // SAFETY: as above.
    unsafe { port.write(0) };
    with_logging(|| tracing::debug!(cid, incoming, assigned, "SLSCreateLayerContext"));
    0
}

/// `SLSSetWindowLayerContext`: read the window's `CAContext` back from now on (or stop, for null).
///
/// # Safety
///
/// `context` must be null or a live `CAContext`.
pub unsafe fn set_window_layer_context(cid: u32, wid: u32, context: *mut c_void) -> i32 {
    let id = WindowId(wid);
    *CONTEXT_SET
        .lock()
        .unwrap_or_else(|poison| poison.into_inner()) = Some(std::time::Instant::now());
    // SAFETY: the caller guarantees null or a live CAContext.
    let context = unsafe { CaContext::retain(context.cast()) };
    with_logging(|| {
        tracing::debug!(
            cid,
            wid,
            set = context.is_some(),
            "SLSSetWindowLayerContext"
        )
    });
    // A replaced or removed context is released after the lock: deallocating one may call back into SkyLight.
    let (unused, start) = {
        let mut state = state();
        match context {
            Some(context) => {
                let previous = state.windows.insert(
                    id,
                    Window {
                        context,
                        bitmap: None,
                        generation: 0,
                        frames: 0,
                        sent: None,
                    },
                );
                let start = !std::mem::replace(&mut state.ticking, true);
                (previous.map(|window| window.context), start)
            }
            None => (
                state.windows.remove(&id).map(|window| window.context),
                false,
            ),
        }
    };
    drop(unused);
    if start {
        tick_later(0);
    }
    0
}

fn tick_later(delay_ms: u64) {
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    darwin::main_after(
        move || {
            tracing::dispatcher::with_default(&dispatch, || {
                darwin::autorelease_pool(tick);
            });
        },
        delay_ms,
    );
}

/// When a window's context was last set: a tick is logged for [`LOG_SECONDS`] after that, so a run shows what each tick did
/// while the window is set up.
static CONTEXT_SET: Mutex<Option<std::time::Instant>> = Mutex::new(None);

/// How long after a context is set every tick outcome is logged.
const LOG_SECONDS: u64 = 5;

/// Log what a tick did for a window, for [`LOG_SECONDS`] after a context was set.
fn outcome(id: WindowId, what: &str) {
    let since = CONTEXT_SET
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .map(|at| at.elapsed());
    if since.is_some_and(|elapsed| elapsed.as_secs() < LOG_SECONDS) {
        with_logging(|| tracing::debug!(wid = id.0, outcome = what, "readback tick"));
    }
}

/// Open the presenter connection if there is none.
fn ensure_link(state: &mut State) -> bool {
    if state.link.is_none() {
        match Link::open() {
            Ok(link) => state.link = Some(link),
            Err(error) => {
                with_logging(
                    || tracing::warn!(%error, "no presenter connection to the compositor"),
                );
                return false;
            }
        }
    }
    true
}

/// Read every window back, then schedule the next pass if any window is left.
fn tick() {
    let ids: Vec<WindowId> = state().windows.keys().copied().collect();
    for id in ids {
        render(id);
    }
    let mut state = state();
    if state.windows.is_empty() {
        state.ticking = false;
    } else {
        drop(state);
        tick_later(TICK_MS);
    }
}

/// Draw one window's layer tree into its buffer and, if it changed, publish it; resend a frame the compositor has not taken.
fn render(id: WindowId) {
    if RENDERING.replace(true) {
        return;
    }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            RENDERING.set(false);
        }
    }
    let _reset = Reset;
    let Some(context) = state()
        .windows
        .get(&id)
        .map(|window| window.context.clone())
    else {
        return;
    };
    let Some(layer) = context.layer() else {
        outcome(id, "skipped: the context has no layer yet");
        return;
    };
    // No frame before the compositor has said its display: a window's backing scale is the larger of its resolution (the
    // layer's `contentsScale`, which AppKit sets from the window) and the display's, and a frame of any other size is refused.
    let display = {
        let mut state = state();
        if !ensure_link(&mut state) {
            outcome(id, "skipped: no presenter connection");
            return;
        }
        state.link.as_ref().and_then(Link::display)
    };
    let bounds = layer.bounds();
    let contents_scale = layer.contents_scale();
    let Some(plan) = plan(display, bounds.size, contents_scale) else {
        outcome(
            id,
            if display.is_none() {
                "skipped: the compositor has not said its display yet"
            } else {
                "skipped: the layer has no size yet"
            },
        );
        return;
    };
    let logical = Size {
        width: f64::from(plan.logical.width),
        height: f64::from(plan.logical.height),
    };
    let existing = state()
        .windows
        .get(&id)
        .and_then(|window| window.bitmap.clone());
    let (bitmap, replaced) = match existing {
        Some(bitmap) if bitmap.matches(logical, plan.scale) => (bitmap, false),
        _ => match Bitmap::new(logical, plan.scale, Some(id)) {
            Some(bitmap) => (bitmap, true),
            None => return,
        },
    };
    let display_scale = display.map(DisplayConfig::scale_factor);
    if replaced {
        with_logging(|| {
            tracing::debug!(
                wid = id.0,
                layer = ?bounds.size,
                contents_scale = contents_scale.get(),
                display_scale = display_scale,
                scale = plan.scale.get(),
                width = plan.pixels.width,
                height = plan.pixels.height,
                bitmap_width = bitmap.size.width,
                bitmap_height = bitmap.size.height,
                "new buffer"
            );
        });
        if let Some(window) = state().windows.get_mut(&id) {
            window.generation = window.generation.wrapping_add(1);
            window.bitmap = Some(bitmap.clone());
            window.sent = None;
        }
    }
    bitmap.render(Some(&context), false, &[], Detail::Full);
    let changed = replaced || bitmap.changed();
    if changed && !bitmap.publish(id) {
        outcome(id, "rendered, blank: nothing to publish");
        return;
    }
    let now = Instant::now();
    let message = {
        let mut state = state();
        let State { windows, link, .. } = &mut *state;
        let Some(window) = windows.get_mut(&id) else {
            return;
        };
        if changed {
            outcome(
                id,
                if replaced {
                    "rendered, new buffer, changed"
                } else {
                    "rendered, changed"
                },
            );
            window.frames = window.frames.wrapping_add(1);
            let sent = Sent {
                wid: id,
                size: bitmap.size,
                stride: bitmap.stride() as u32,
                generation: window.generation,
                frame: window.frames,
                at: now,
            };
            window.sent = Some(sent);
            sent.message()
        } else if let (Some(sent), Some(link)) = (window.sent.as_mut(), link.as_ref())
            && sent.due(link, now)
        {
            sent.at = now;
            let message = sent.message();
            outcome(
                id,
                "rendered, unchanged, but the last frame is not acknowledged: sent again",
            );
            message
        } else {
            outcome(id, "rendered, unchanged");
            return;
        }
    };
    let mut state = state();
    if !ensure_link(&mut state) {
        return;
    }
    let sent = state.link.as_mut().map(|link| link.send(&message));
    if let Some(Err(error)) = sent {
        with_logging(|| tracing::warn!(%error, "presenter connection lost"));
        state.link = None;
    } else if let ClientMessage::Flush {
        wid,
        size,
        frame,
        generation,
        ..
    } = message
    {
        with_logging(|| {
            tracing::debug!(
                wid = wid.0,
                width = size.width,
                height = size.height,
                generation,
                frame,
                "frame presented"
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_probe_fails_and_a_real_call_gets_an_id_and_no_port() {
        let null = std::ptr::null_mut;
        // SAFETY: null pointers are allowed by the contract.
        let probe = unsafe { create_layer_context(0x21c_ef90, null(), null()) };
        assert_eq!(probe, FAILURE);
        let (mut id, mut port) = (0u32, 7u32);
        // SAFETY: pointers to locals.
        let made = unsafe { create_layer_context(5, &raw mut id, &raw mut port) };
        assert_eq!((made, port), (0, 0));
        assert_ne!(id, 0);
        let (mut mine, mut other) = (id + 100, 7u32);
        // SAFETY: pointers to locals.
        let kept = unsafe { create_layer_context(5, &raw mut mine, &raw mut other) };
        assert_eq!(kept, 0);
        assert_eq!(mine, id + 100, "an id the caller brought is kept");
        // Setting a null context for a window nobody set is a no-op that succeeds.
        // SAFETY: null is allowed by the contract.
        let unset = unsafe { set_window_layer_context(5, 123, std::ptr::null_mut()) };
        assert_eq!(unset, 0);
    }
}
