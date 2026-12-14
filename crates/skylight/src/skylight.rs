//! The process-wide SkyLight state.

use crate::client::Client;
use crate::display::DisplayState;
use crate::event::Events;
use crate::input::Input;
use crate::window::{Observer, Registry};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use sugarplum_models::env::skylight::EventPath;

/// Everything SkyLight keeps for its app. `sugarplum-skylight-ffi` holds the one value
/// in its `static SKYLIGHT`. Methods that send to WindowServer or schedule work on
/// the run loop need it to live as long as the process.
///
/// Each part has its own lock. The only state outside is thread-local: the
/// reentrancy guard around window rendering (`window.rs`) and the main thread's
/// menu and mouse tracking, which holds AppKit objects (`appkit.rs`). `sugarplum-sys`
/// keeps the swizzled methods' handlers and original implementations.
///
/// # Lock order
///
/// Take locks only in this order. Skipping one is fine.
///
/// 1. `render`, held across a window's whole flush, including the `Flush` send.
/// 2. `client`, held while a message is written and during the `Connect`
///    handshake, but not while any other reply is awaited.
/// 3. The leaves: `windows`, `input`, the event port, the observer's state, the
///    display's port and a connection's pending replies. Nothing else is locked,
///    and no reply is awaited, while a leaf is held.
///
/// The IPC reader thread takes only leaves, never `render` or `client`. That way
/// it can always deliver the reply that a thread holding either of those is
/// waiting for. Work that needs more, such as anything that sends a request, is
/// scheduled on the main run loop.
#[derive(Default)]
pub struct SkyLight {
    pub(crate) client: Mutex<Client>,
    pub(crate) input: Mutex<Input>,
    /// Whether input goes straight to AppKit, chosen at the first input event.
    pub(crate) event_path: OnceLock<EventPath>,
    pub(crate) windows: Mutex<Registry>,
    pub(crate) render: Mutex<()>,
    pub(crate) observer: Observer,
    pub(crate) repaint_pending: AtomicBool,
    next_context_id: AtomicU32,
    /// The native event class, queue and Mach port.
    pub events: Events,
    /// The display's compatibility port and one-time log messages.
    pub display: DisplayState,
}

impl SkyLight {
    /// A SkyLight that has not connected yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// An ID for a new `CAContext`. Never 0.
    pub fn next_context_id(&self) -> u32 {
        self.next_context_id
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1)
            .max(1)
    }
}
