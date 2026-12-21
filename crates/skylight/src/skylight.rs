//! The process-wide SkyLight state.

use crate::client::Client;
use crate::display::DisplayState;
use crate::event::Events;
use crate::input::Input;
use crate::window::{Observer, Registry};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Everything SkyLight keeps for its app. `sugarplum-skylight-ffi` holds the one value
/// in its `static SKYLIGHT`. Methods that send to WindowServer or schedule work on
/// the run loop need it to live as long as the process.
///
/// Each part has its own lock. The only state outside is thread-local: the
/// reentrancy guard around window rendering (`window.rs`) and the main thread's
/// menu tracking (`appkit.rs`). `sugarplum-sys` keeps the status menu handler
/// and original implementation.
///
/// # Lock order
///
/// Take locks only in this order. Skipping one is fine.
///
/// 1. `render`, held across a window's whole flush, including the `Flush` send.
/// 2. `client`, held while a message is written and during the `Connect`
///    handshake, but not while any other reply is awaited.
/// 3. The leaves: `windows`, `transactions`, `input`, the event port, the observer's state, the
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
    /// The buttons and modifiers WindowServer last pushed, read without a lock.
    pub input_state: crate::input::InputStateCache,
    pub(crate) windows: Mutex<Registry>,
    /// The operations of the transactions that are open, a leaf lock.
    pub(crate) transactions: Mutex<crate::transaction::Transactions>,
    pub(crate) render: Mutex<()>,
    pub(crate) observer: Observer,
    pub(crate) repaint_pending: AtomicBool,
    /// Counts menus opening and closing, so the repaints a close schedules can tell they are old.
    pub(crate) settle_epoch: AtomicU64,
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
