//! Darwin ABI types, the main run loop, Mach ports and process facts.

use std::ffi::c_void;
use std::ptr::null_mut;

use crate::Unavailable;
use crate::late::late_bound;

pub use objc2_core_foundation::{CGPoint as Point, CGRect as Rect, CGSize as Size};

/// An untyped pointer in a Darwin C ABI.
pub type Raw = *mut c_void;

/// Run `operation` on the main run loop, in the default mode or in all common modes.
pub fn run_loop_schedule(operation: impl Fn() + Send + 'static, common_modes: bool) {
    use objc2_core_foundation::{CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode};
    let Some(run_loop) = CFRunLoop::main() else {
        return;
    };
    let block = block2::RcBlock::new(operation);
    let mode = if common_modes {
        // SAFETY: CoreFoundation initializes this constant before any code runs.
        unsafe { kCFRunLoopCommonModes }
    } else {
        // SAFETY: as above.
        unsafe { kCFRunLoopDefaultMode }
    };
    // SAFETY: the mode is a CFString, and CoreFoundation copies the block before
    // returning. The operation is `Send`, so it can run on the main thread.
    unsafe { run_loop.perform_block(mode.map(AsRef::as_ref), Some(&block)) };
    run_loop.wake_up();
}

type ObserverBlock = block2::Block<dyn Fn(Raw, usize)>;

late_bound! {
    observer_create = c"CFRunLoopObserverCreateWithHandler":
        unsafe extern "C" fn(Raw, usize, u8, isize, *const ObserverBlock) -> Raw;
    run_loop_main = c"CFRunLoopGetMain": unsafe extern "C" fn() -> Raw;
    add_observer = c"CFRunLoopAddObserver": unsafe extern "C" fn(Raw, Raw, Raw);
}

/// Observe the main run loop in the common modes for the given activity mask,
/// repeating, at the given observer order. The observer lives for the process.
///
/// `handler` runs on the main thread inside the run loop callout. Returns whether
/// the observer was installed.
///
/// # Errors
/// If CoreFoundation is not loaded.
pub fn run_loop_observe(
    activities: usize,
    order: isize,
    handler: impl Fn() + 'static,
) -> Result<bool, Unavailable> {
    let (create, main, add) = (observer_create()?, run_loop_main()?, add_observer()?);
    // SAFETY: CoreFoundation initializes this constant before any code runs.
    let Some(mode) = (unsafe { objc2_core_foundation::kCFRunLoopCommonModes }) else {
        return Ok(false);
    };
    let mode: Raw = std::ptr::from_ref(mode).cast_mut().cast();
    let block = block2::RcBlock::new(move |_observer: Raw, _activity: usize| handler());
    // SAFETY: the arguments follow CFRunLoopObserverCreateWithHandler, which
    // copies the block. The observer keeps it for the process.
    let observer = unsafe { create(null_mut(), activities, 1, order, &*block) };
    if observer.is_null() {
        return Ok(false);
    }
    // SAFETY: CFRunLoopGetMain takes no arguments.
    let run_loop = unsafe { main() };
    // SAFETY: the run loop, observer and mode are all live.
    unsafe { add(run_loop, observer, mode) };
    Ok(true)
}

/// Run `operation` on the main queue after `delay_ms` milliseconds.
pub fn main_after(operation: impl FnOnce() + Send + 'static, delay_ms: u64) {
    let delay = std::time::Duration::from_millis(delay_ms);
    if let Ok(when) = dispatch2::DispatchTime::try_from(delay) {
        let _ = dispatch2::DispatchQueue::main().after(when, operation);
    }
}

/// Whether the caller is on the process's main thread.
pub fn main_thread() -> bool {
    objc2::MainThreadMarker::new().is_some()
}

/// Run `operation` inside an Objective-C autorelease pool.
pub fn autorelease_pool<T>(operation: impl FnOnce() -> T + objc2::rc::AutoreleaseSafe) -> T {
    objc2::rc::autoreleasepool(|_| operation())
}

/// Allocate a receive right with a send right, like SkyLight's event port.
///
/// Returns `MACH_PORT_NULL` (0) on failure.
pub fn mach_port_create() -> u32 {
    use mach2::{mach_port::*, message::MACH_MSG_TYPE_MAKE_SEND, port::*, traps::mach_task_self};
    // SAFETY: returns the calling task's own port.
    let task = unsafe { mach_task_self() };
    let mut port = MACH_PORT_NULL;
    // SAFETY: `port` is a valid out pointer.
    if unsafe { mach_port_allocate(task, MACH_PORT_RIGHT_RECEIVE, &mut port) } != 0 {
        return MACH_PORT_NULL;
    }
    // SAFETY: `port` is the receive right just allocated in this task.
    if unsafe { mach_port_insert_right(task, port, port, MACH_MSG_TYPE_MAKE_SEND) } != 0 {
        // Destroy the receive right on a partial failure.
        // SAFETY: this task still owns the one reference.
        unsafe { mach_port_mod_refs(task, port, MACH_PORT_RIGHT_RECEIVE, -1) };
        return MACH_PORT_NULL;
    }
    port
}

/// Send an empty message with `id` to `port` without blocking.
///
/// A full queue counts as success: the reader already has a wake-up pending.
pub fn mach_port_wake(port: u32, id: i32) -> bool {
    use mach2::{message::*, port::MACH_PORT_NULL};
    let mut message = mach_msg_header_t {
        msgh_bits: MACH_MSGH_BITS(MACH_MSG_TYPE_COPY_SEND, 0),
        msgh_size: std::mem::size_of::<mach_msg_header_t>() as u32,
        msgh_remote_port: port,
        msgh_local_port: MACH_PORT_NULL,
        msgh_voucher_port: MACH_PORT_NULL,
        msgh_id: id,
    };
    // SAFETY: the message has no body or descriptors, its size is the header's
    // and the send does not block.
    let result = unsafe {
        mach_msg(
            &mut message,
            MACH_SEND_MSG | MACH_SEND_TIMEOUT,
            message.msgh_size,
            0,
            MACH_PORT_NULL,
            0,
            MACH_PORT_NULL,
        )
    };
    result == 0 || result == MACH_SEND_TIMED_OUT
}

/// Receive one pending message on `port` without blocking and return its ID.
pub fn mach_port_receive(port: u32) -> Option<i32> {
    use mach2::message::*;
    #[repr(C)]
    struct Message {
        header: mach_msg_header_t,
        trailer: [u8; 64],
    }
    let mut message = Message {
        header: mach_msg_header_t {
            msgh_bits: 0,
            msgh_size: 0,
            msgh_remote_port: 0,
            msgh_local_port: 0,
            msgh_voucher_port: 0,
            msgh_id: 0,
        },
        trailer: [0; 64],
    };
    // SAFETY: the receive size is the buffer's size and a zero timeout does not block.
    let status = unsafe {
        mach_msg(
            &mut message.header,
            MACH_RCV_MSG | MACH_RCV_TIMEOUT,
            0,
            std::mem::size_of::<Message>() as u32,
            port,
            0,
            0,
        )
    };
    (status == 0).then_some(message.header.msgh_id)
}

/// Monotonic time since boot in nanoseconds.
pub fn mach_time_ns() -> u64 {
    use mach2::mach_time::{mach_absolute_time, mach_timebase_info, mach_timebase_info_data_t};
    static TIMEBASE: std::sync::OnceLock<mach_timebase_info_data_t> = std::sync::OnceLock::new();
    let base = TIMEBASE.get_or_init(|| {
        let mut value = mach_timebase_info_data_t::default();
        // SAFETY: `value` is a valid out pointer.
        unsafe { mach_timebase_info(&mut value) };
        value
    });
    // SAFETY: takes no arguments.
    let ticks = unsafe { mach_absolute_time() };
    ticks.saturating_mul(u64::from(base.numer)) / u64::from(base.denom.max(1))
}

/// The real user ID of this process.
pub fn user_id() -> u32 {
    // SAFETY: takes no arguments and cannot fail.
    unsafe { libc::getuid() }
}
