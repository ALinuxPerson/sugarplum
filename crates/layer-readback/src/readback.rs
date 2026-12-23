//! The two replaced calls and the readback tick.

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use sugarplum_models::{DisplayConfig, Pid, WindowId, paths};
use sugarplum_sys::darwin;
use sugarplum_sys::quartzcore::{CaContext, Layer};

use crate::FAILURE;
use crate::bitmap::Bitmap;
use crate::present::plan;
use crate::presenter::Presenter;
use crate::table::{Drawn, Table};

thread_local! {
    /// Set while this thread draws a layer tree, so a call back into SkyLight does not draw again.
    static RENDERING: Cell<bool> = const { Cell::new(false) };
}

/// How long after a context is set every tick outcome is logged, so a run shows what each tick did while the window is
/// set up.
const LOG_FOR: Duration = Duration::from_secs(5);

/// The windows and when a context was last set.
#[derive(Default)]
struct State {
    table: Table<CaContext, Bitmap>,
    context_set: Option<Instant>,
}

/// Everything the two C entry points share, which carry no context pointer of their own: the process has one.
struct Library {
    /// The library's log. The library runs inside another app's process and must leave its subscriber alone, so
    /// every entry point, the tick and the threads run inside a scope that uses this one.
    dispatch: tracing::Dispatch,
    state: Mutex<State>,
    presenter: Arc<Presenter>,
    next_context: AtomicU32,
}

static LIBRARY: OnceLock<Library> = OnceLock::new();

fn library() -> &'static Library {
    LIBRARY.get_or_init(|| {
        // Before the log opens, which would create the directory without the shared mode.
        let _ = paths::create_runtime_dirs(paths::runtime_dir().to_darling());
        Library {
            dispatch: sugarplum_logging::dispatch(
                paths::layer_readback_log(Pid::current()).as_ref(),
            ),
            state: Mutex::default(),
            presenter: Presenter::new(paths::layer_readback_socket().into_path_buf()),
            next_context: AtomicU32::new(1),
        }
    })
}

impl Library {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn with_logging<T>(&self, operation: impl FnOnce() -> T) -> T {
        tracing::dispatcher::with_default(&self.dispatch, operation)
    }

    /// Run the next tick on the main queue after `delay`.
    fn tick_later(&'static self, delay: Duration) {
        darwin::main_after(
            move || self.with_logging(|| darwin::autorelease_pool(|| self.tick())),
            delay,
        );
    }

    /// Log what a tick did for a window, for [`LOG_FOR`] after a context was set.
    fn outcome(&self, id: WindowId, what: &str) {
        let recent = self
            .state()
            .context_set
            .is_some_and(|at| at.elapsed() < LOG_FOR);
        if recent {
            tracing::debug!(wid = id.0, outcome = what, "readback tick");
        }
    }

    /// Read every window back, then schedule the next pass if any window is left.
    fn tick(&'static self) {
        let gone = self.presenter.take_gone();
        let begin = self.state().table.begin_tick(&gone);
        if !gone.is_empty() {
            tracing::debug!(windows = ?gone, "windows the compositor says are gone");
        }
        // The compositor removes a gone window's buffer file, but a tick that ran before the news could have made it
        // again for a new buffer. Window IDs are not reused, so the file is this window's alone.
        for &wid in &gone {
            let path = paths::backing(Pid::current(), wid).to_darling();
            if let Err(error) = std::fs::remove_file(&path)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::debug!(wid = wid.0, %error, "gone window's buffer not removed");
            }
        }
        // Released here, after the lock: deallocating a `CAContext` may call back into SkyLight.
        drop(begin.removed);
        if begin.work.is_empty() {
            // The table is empty: the next `SLSSetWindowLayerContext` starts the tick again.
            return;
        }
        let display = self.presenter.display();
        for (id, context, buffer) in begin.work {
            self.render(id, &context, buffer, display);
        }
        let delay = self.state().table.next_delay(Instant::now());
        self.tick_later(delay);
    }

    /// Draw one window's layer tree into its buffer and, if it changed, publish it and hand the frame to the writer; hand
    /// it a frame the compositor has not taken again.
    fn render(
        &self,
        id: WindowId,
        context: &CaContext,
        buffer: Option<Bitmap>,
        display: Option<DisplayConfig>,
    ) {
        /// Log one line for each layer of a window's tree, each before its sublayers.
        fn log_layer_tree(id: WindowId, root: &Layer) {
            let tree = root.describe();
            for layer in &tree.layers {
                tracing::trace!(
                    wid = id.0,
                    depth = layer.depth,
                    class = %layer.class,
                    frame = ?layer.frame,
                    bounds = ?layer.bounds,
                    hidden = layer.hidden,
                    opacity = layer.opacity,
                    corner_radius = layer.corner_radius,
                    masks_to_bounds = layer.masks_to_bounds,
                    background_color = ?layer.background_color,
                    has_contents = layer.has_contents,
                    compositing_filter = ?layer.compositing_filter,
                    filters = ?layer.filters,
                    background_filters = ?layer.background_filters,
                    "layer tree"
                );
            }
            tracing::trace!(
                wid = id.0,
                layers = tree.layers.len(),
                cut = tree.cut,
                "layer tree ends"
            );
        }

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
        let Some(layer) = context.layer() else {
            self.outcome(id, "skipped: the context has no layer yet");
            return;
        };
        let bounds = layer.bounds();
        let contents_scale = layer.contents_scale();
        // No frame before the compositor has said its display: a window's backing scale is the larger of its resolution
        // (the layer's `contentsScale`, which AppKit sets from the window) and the display's, and a frame of any other
        // size is refused.
        // The root layer's own space is the window's: its size is the window's size in desktop points.
        let Some(plan) = plan(display, bounds.size.cast_unit(), contents_scale) else {
            self.outcome(
                id,
                if display.is_none() {
                    "skipped: the compositor has not said its display yet"
                } else {
                    "skipped: the layer has no size yet"
                },
            );
            return;
        };
        let (bitmap, replaced) = match buffer {
            Some(bitmap) if bitmap.matches(plan.logical, plan.scale) => (bitmap, false),
            _ => match Bitmap::new(plan.logical, plan.scale, id) {
                Some(bitmap) => (bitmap, true),
                None => {
                    tracing::debug!(wid = id.0, "no bitmap context for the window");
                    return;
                }
            },
        };
        if replaced {
            let display_scale = display.map(DisplayConfig::scale_factor);
            tracing::debug!(
                wid = id.0,
                layer = ?bounds.size,
                contents_scale = contents_scale.get(),
                display_scale,
                scale = plan.scale.get(),
                width = plan.pixels.width,
                height = plan.pixels.height,
                bitmap_width = bitmap.size.width,
                bitmap_height = bitmap.size.height,
                "new buffer"
            );
        }
        bitmap.render(context, id);
        if replaced && tracing::enabled!(tracing::Level::TRACE) {
            log_layer_tree(id, &layer);
        }
        let changed = replaced || bitmap.changed();
        let published = changed && bitmap.publish(id);
        if changed && !published {
            self.outcome(id, "rendered, blank: nothing to publish");
        }
        let drawn = Drawn {
            new_buffer: replaced.then(|| bitmap.clone()),
            changed: published,
            size: bitmap.size,
            stride: bitmap.stride(),
        };
        let presenter = &self.presenter;
        let frame = self
            .state()
            .table
            .record(id, drawn, Instant::now(), |sent| {
                presenter.is_accepted(sent.wid, sent.generation, sent.frame)
            });
        match frame {
            Some(frame) => {
                self.outcome(
                    id,
                    match (published, replaced) {
                        (true, true) => "rendered, new buffer, changed",
                        (true, false) => "rendered, changed",
                        (false, _) => {
                            "rendered, unchanged, but the last frame is not acknowledged: sent again"
                        }
                    },
                );
                self.presenter.submit(frame);
            }
            None if !changed => self.outcome(id, "rendered, unchanged"),
            None => {}
        }
    }
}

/// `SLSCreateLayerContext`: with null out pointers (QuartzCore's probe) fail, so QuartzCore keeps its context local;
/// otherwise give the context a fresh id and no port, as the Rust overlay does.
///
/// Apple's call only writes its two out parameters, never reads them, and neither does this: the id is always one the
/// library made, whatever the memory held. Checked in the disassembly of Big Sur `20G1443`'s SkyLight: the arguments
/// are `int cid`, `uint32_t *context_id` (second) and `mach_port_t *port` (third), the result is an `int`; with either
/// pointer null it stores 0 through the other and returns 1000 (or its `cid` for the probe's `0x21cef90`, which this
/// replacement fails on purpose), otherwise it asks WindowServer over Mach and stores the answer. What a Mach failure
/// returns is not something the library can say.
///
/// # Safety
///
/// `context_id` and `port` must each be null or valid for a `u32` write. They are only written.
#[allow(unsafe_code)]
pub unsafe fn create_layer_context(cid: u32, context_id: *mut u32, port: *mut u32) -> i32 {
    let library = library();
    if context_id.is_null() || port.is_null() {
        if !context_id.is_null() {
            // SAFETY: non-null, so valid for a write by the caller's contract.
            unsafe { context_id.write(0) };
        }
        if !port.is_null() {
            // SAFETY: non-null, so valid for a write by the caller's contract.
            unsafe { port.write(0) };
        }
        library.with_logging(|| tracing::debug!(cid, "SLSCreateLayerContext probe refused"));
        return FAILURE;
    }
    // A context id no earlier call of this process has had (0 is not one).
    let assigned = loop {
        let id = library.next_context.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            break id;
        }
    };
    // SAFETY: non-null, so valid for a write by the caller's contract; the old value is never read.
    unsafe { context_id.write(assigned) };
    // SAFETY: as above.
    unsafe { port.write(0) };
    library.with_logging(|| tracing::debug!(cid, assigned, "SLSCreateLayerContext"));
    0
}

/// `SLSSetWindowLayerContext`: read the window's `CAContext` back from now on; a context set again for a window
/// replaces the old one.
///
/// Returns 0, and [`FAILURE`] (1000) for a null context, as Apple's does. Checked in the disassembly of Big Sur
/// `20G1443`'s SkyLight: the arguments are `int cid`, `uint32_t wid` and `CAContext *context`, the result is an `int`.
/// Apple's returns 1000 for a null context (it does not detach anything), for a window id its connection does not know
/// and for a window that is not a layer-hosting one (both lookups the library cannot make), the `mach_msg` error if
/// sending the id to WindowServer fails (not knowable either), and 0 when it kept the context. Only the null context
/// is verified to be recognised here; the other cases answer 0.
///
/// # Safety
///
/// `context` must be null or a live `CAContext`.
#[allow(unsafe_code)]
pub unsafe fn set_window_layer_context(cid: u32, wid: u32, context: *mut c_void) -> i32 {
    let library = library();
    // SAFETY: the caller guarantees null or a live CAContext.
    let Some(context) = (unsafe { CaContext::retain(context) }) else {
        library
            .with_logging(|| tracing::debug!(cid, wid, "SLSSetWindowLayerContext: null context"));
        return FAILURE;
    };
    library.with_logging(|| tracing::debug!(cid, wid, "SLSSetWindowLayerContext"));
    let now = Instant::now();
    let (previous, start) = {
        let mut state = library.state();
        state.context_set = Some(now);
        state.table.set(WindowId(wid), context, now)
    };
    // A replaced context is released after the lock: deallocating one may call back into SkyLight.
    drop(previous);
    library.presenter.ensure_running(library.dispatch.clone());
    if start {
        library.tick_later(Duration::ZERO);
    }
    0
}

#[cfg(test)]
#[allow(unsafe_code)]
mod tests {
    use super::*;

    #[test]
    fn the_probe_fails_and_a_real_call_always_gets_a_fresh_id_and_no_port() {
        let null = std::ptr::null_mut;
        // SAFETY: null pointers are allowed by the contract.
        let probe = unsafe { create_layer_context(0x21c_ef90, null(), null()) };
        assert_eq!(probe, FAILURE);
        // One null pointer: the other is zeroed and the call fails, as Apple's does.
        let mut id = 9u32;
        // SAFETY: a pointer to a local, and null.
        let half = unsafe { create_layer_context(5, &raw mut id, null()) };
        assert_eq!((half, id), (FAILURE, 0));
        let (mut first, mut port) = (0u32, 7u32);
        // SAFETY: pointers to locals.
        let made = unsafe { create_layer_context(5, &raw mut first, &raw mut port) };
        assert_eq!((made, port), (0, 0));
        assert_ne!(first, 0);
        // The id the caller's memory held is not read and not kept, whatever it was; two calls never give one id.
        let brought = first + 100;
        let (mut mine, mut other) = (brought, 7u32);
        // SAFETY: pointers to locals.
        let fresh = unsafe { create_layer_context(5, &raw mut mine, &raw mut other) };
        assert_eq!(fresh, 0);
        assert_ne!(mine, brought, "an id the caller brought is not kept");
        assert_ne!(mine, first);
        assert_ne!(mine, 0);
    }

    #[test]
    fn a_null_context_is_refused_with_1000_and_changes_nothing() {
        // Before: the replacement answered 0 for a null context, where Apple's answers 1000.
        // SAFETY: null is allowed by the contract.
        let unset = unsafe { set_window_layer_context(5, 123, std::ptr::null_mut()) };
        assert_eq!(unset, FAILURE);
        assert!(library().state().table.is_empty());
    }
}
