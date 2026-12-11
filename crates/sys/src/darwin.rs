//! Darwin ABI primitives shared by the framework adapters.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::NonNull;

pub type Raw = *mut c_void;
pub type Callback = extern "C" fn(Raw);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub origin: Point,
    pub size: Size,
}

#[allow(unsafe_code)]
unsafe extern "C" {
    fn dlsym(handle: Raw, name: *const c_char) -> Raw;
    pub fn a4d_open_application_event() -> i32;
    pub fn a4d_register_cf_type(
        finalize: extern "C" fn(Raw),
        describe: extern "C" fn(Raw) -> Raw,
    ) -> usize;
    pub fn _CFRuntimeCreateInstance(
        allocator: Raw,
        type_id: usize,
        extra_bytes: isize,
        category: Raw,
    ) -> Raw;
}

#[allow(unsafe_code)]
pub fn symbol(name: &CStr) -> Option<NonNull<c_void>> {
    // RTLD_DEFAULT in Darwin's dlfcn.h. The caller must identify the symbol's ABI.
    NonNull::new(unsafe { dlsym((-2isize) as Raw, name.as_ptr()) })
}

#[allow(unsafe_code)]
pub fn run_loop_schedule(operation: impl Fn() + Send + 'static, common_modes: bool) {
    use objc2_core_foundation::{CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode};
    let Some(run_loop) = CFRunLoop::main() else {
        return;
    };
    let block = block2::RcBlock::new(operation);
    // These constants are retained by CoreFoundation, and it copies the block
    // before returning. The operation can run safely on the main thread.
    unsafe {
        let mode = if common_modes {
            kCFRunLoopCommonModes
        } else {
            kCFRunLoopDefaultMode
        };
        run_loop.perform_block(mode.map(AsRef::as_ref), Some(&block));
    }
    run_loop.wake_up();
}

pub fn main_after(operation: impl FnOnce() + Send + 'static, delay_ms: u64) {
    let delay = std::time::Duration::from_millis(delay_ms);
    if let Ok(when) = dispatch2::DispatchTime::try_from(delay) {
        let _ = dispatch2::DispatchQueue::main().after(when, operation);
    }
}

pub fn main_thread() -> bool {
    objc2::MainThreadMarker::new().is_some()
}

pub fn autorelease_pool<T>(operation: impl FnOnce() -> T + objc2::rc::AutoreleaseSafe) -> T {
    objc2::rc::autoreleasepool(|_| operation())
}

#[allow(unsafe_code)]
pub fn mach_port_create() -> u32 {
    use mach2::{mach_port::*, message::MACH_MSG_TYPE_MAKE_SEND, port::*, traps::mach_task_self};
    // Allocate one receive right, then insert its send right like SkyLight's
    // event port. Destroy the receive right on a partial failure.
    unsafe {
        let task = mach_task_self();
        let mut port = MACH_PORT_NULL;
        if mach_port_allocate(task, MACH_PORT_RIGHT_RECEIVE, &mut port) != 0 {
            return MACH_PORT_NULL;
        }
        if mach_port_insert_right(task, port, port, MACH_MSG_TYPE_MAKE_SEND) != 0 {
            mach_port_mod_refs(task, port, MACH_PORT_RIGHT_RECEIVE, -1);
            return MACH_PORT_NULL;
        }
        port
    }
}

#[allow(unsafe_code)]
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
    // The message has no body or descriptors and uses a nonblocking send.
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

#[allow(unsafe_code)]
pub fn mach_time_ns() -> u64 {
    use mach2::mach_time::{mach_absolute_time, mach_timebase_info, mach_timebase_info_data_t};
    static TIMEBASE: std::sync::OnceLock<mach_timebase_info_data_t> = std::sync::OnceLock::new();
    let base = TIMEBASE.get_or_init(|| {
        let mut value = mach_timebase_info_data_t::default();
        unsafe { mach_timebase_info(&mut value) };
        value
    });
    let ticks = unsafe { mach_absolute_time() };
    ticks.saturating_mul(u64::from(base.numer)) / u64::from(base.denom.max(1))
}

/// Resolve a late-bound Darwin function with the signature supplied by the caller.
#[macro_export]
macro_rules! darwin_fn {
    ($name:expr, $ty:ty) => {
        $crate::darwin::symbol($name)
            .map(|address| std::mem::transmute::<*mut std::ffi::c_void, $ty>(address.as_ptr()))
    };
}

#[allow(unsafe_code)]
pub fn user_id() -> u32 {
    unsafe { libc::getuid() }
}
