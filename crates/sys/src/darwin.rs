//! Darwin ABI types, dispatch queues and sockets.

pub use objc2_core_foundation::{CGPoint as Point, CGRect as Rect, CGSize as Size};
use std::ffi::c_void;
use std::time::Duration;

/// An untyped pointer in a Darwin C ABI.
pub type Raw = *mut c_void;

/// Run `operation` on the main queue after `delay`.
pub fn main_after(operation: impl FnOnce() + Send + 'static, delay: Duration) {
    if let Ok(when) = dispatch2::DispatchTime::try_from(delay) {
        let _ = dispatch2::DispatchQueue::main().after(when, operation);
    }
}

/// Call `handler` on the main thread every time the main run loop is about to sleep in one of the common modes, after the
/// observers of a lower `order`. Returns whether the observer was installed. It stays until the process ends.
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
    // The run loop retains the observer.
    run_loop.add_observer(Some(&observer), Some(mode));
    true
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

/// Run `operation` inside an Objective-C autorelease pool.
pub fn autorelease_pool<T>(operation: impl FnOnce() -> T + objc2::rc::AutoreleaseSafe) -> T {
    objc2::rc::autoreleasepool(|_| operation())
}
