//! Darwin ABI types, the main run loop, Mach ports and process facts.

pub use objc2_core_foundation::{CGPoint as Point, CGRect as Rect, CGSize as Size};
use std::ffi::c_void;

/// An untyped pointer in a Darwin C ABI.
pub type Raw = *mut c_void;

/// The run loop modes a scheduled operation runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunLoopModes {
    /// Only `kCFRunLoopDefaultMode`, so not during menu or event tracking.
    Default,
    /// All common modes.
    Common,
}

/// Run `operation` on the main run loop.
pub fn run_loop_schedule(operation: impl Fn() + Send + 'static, modes: RunLoopModes) {
    use objc2_core_foundation::{CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode};
    let Some(run_loop) = CFRunLoop::main() else {
        return;
    };
    let block = block2::RcBlock::new(operation);
    let mode = match modes {
        // SAFETY: CoreFoundation initializes this constant before any code runs.
        RunLoopModes::Common => unsafe { kCFRunLoopCommonModes },
        // SAFETY: as above.
        RunLoopModes::Default => unsafe { kCFRunLoopDefaultMode },
    };
    // SAFETY: the mode is a CFString, and CoreFoundation copies the block before
    // returning. The operation is `Send`, so it can run on the main thread.
    unsafe { run_loop.perform_block(mode.map(AsRef::as_ref), Some(&block)) };
    run_loop.wake_up();
}

/// Install a repeating observer before the main run loop sleeps in common modes.
pub fn observe_before_waiting(order: isize, handler: impl Fn() + Send + Sync + 'static) -> bool {
    use objc2_core_foundation::{
        CFRunLoop, CFRunLoopActivity, CFRunLoopObserver, kCFRunLoopCommonModes,
    };
    let Some(run_loop) = CFRunLoop::main() else {
        return false;
    };
    // SAFETY: the linked CoreFoundation framework initializes this constant.
    let Some(mode) = (unsafe { kCFRunLoopCommonModes }) else {
        return false;
    };
    let block =
        block2::RcBlock::new(move |_: *mut CFRunLoopObserver, _: CFRunLoopActivity| handler());
    // SAFETY: CoreFoundation copies the block. Its captures can run on the
    // main thread and outlive this call.
    let observer = unsafe {
        CFRunLoopObserver::with_handler(
            None,
            CFRunLoopActivity::BeforeWaiting.bits(),
            true,
            order,
            Some(&block),
        )
    };
    let Some(observer) = observer else {
        return false;
    };
    // The run loop retains the observer until removal.
    run_loop.add_observer(Some(&observer), Some(mode));
    true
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
