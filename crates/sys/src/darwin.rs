//! Darwin ABI types, the main run loop, Mach ports and process facts.

pub use objc2_core_foundation::{CGPoint as Point, CGRect as Rect, CGSize as Size};
use std::ffi::c_void;
use std::time::Duration;
use sugarplum_models::HostTime;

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

/// Run `operation` on the main queue after `delay`.
pub fn main_after(operation: impl FnOnce() + Send + 'static, delay: Duration) {
    if let Ok(when) = dispatch2::DispatchTime::try_from(delay) {
        let _ = dispatch2::DispatchQueue::main().after(when, operation);
    }
}

/// Run `operation` once on a background dispatch queue, so that it never runs on the calling thread (and not on the
/// main queue either). A library that must not block the app's main thread uses it to start its own threads.
pub fn background(operation: impl FnOnce() + Send + 'static) {
    use dispatch2::{DispatchQueue, DispatchQueueGlobalPriority, GlobalQueueIdentifier};
    DispatchQueue::global_queue(GlobalQueueIdentifier::Priority(
        DispatchQueueGlobalPriority::Default,
    ))
    .exec_async(operation);
}

/// Make a write to the socket `fd` whose peer is gone fail with `EPIPE`, rather than raise `SIGPIPE` in the process.
///
/// # Errors
/// If the system refuses the option.
pub fn set_no_sigpipe(fd: std::os::fd::BorrowedFd<'_>) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    let on: libc::c_int = 1;
    // SAFETY: `fd` is a descriptor the caller keeps open for the call, `on` is a live `c_int` and its size is the
    // option's length.
    let result = unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_NOSIGPIPE,
            (&raw const on).cast(),
            libc::socklen_t::try_from(size_of::<libc::c_int>()).unwrap_or(4),
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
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

/// The present on the host's monotonic clock, from `mach_absolute_time`.
pub fn host_time() -> HostTime {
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
    HostTime::from_nanos(ticks.saturating_mul(u64::from(base.numer)) / u64::from(base.denom.max(1)))
}

/// The real user ID of this process.
pub fn user_id() -> u32 {
    // SAFETY: takes no arguments and cannot fail.
    unsafe { libc::getuid() }
}
