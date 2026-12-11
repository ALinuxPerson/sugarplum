//! C ABI boundary for the SkyLight overlay.

#[cfg(target_os = "macos")]
mod display;
#[cfg(target_os = "macos")]
mod event_queue;

mod logging;

use a4d_base::AquaIpcMsg;
use a4d_skylight::Client;
use std::sync::Mutex;

static CLIENT: Mutex<Client> = Mutex::new(Client::new());

// This bridge is internal to the final framework. Both callbacks are native
// functions kept alive with the framework and receive inputs by value.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn a4d_skylight_send(
    message: AquaIpcMsg,
    on_input: extern "C" fn(AquaIpcMsg),
    open_application: extern "C" fn(),
) {
    let Ok(mut client) = CLIENT.lock() else {
        return;
    };
    logging::with_logging(|| {
        client.send(message, move |input| on_input(input), || open_application());
    });
}

// During the split migration the legacy window code still owns display setup.
#[cfg(target_os = "macos")]
mod exports {
    #[allow(unsafe_code)]
    unsafe extern "C" {
        fn a4d_skylight_init_display();
    }

    #[allow(unsafe_code)]
    pub(super) fn initialize_display() {
        // The linked display adapter is synchronized and takes no arguments.
        unsafe { a4d_skylight_init_display() };
    }

    #[allow(unsafe_code)]
    #[unsafe(no_mangle)]
    pub extern "C" fn SLSMainConnectionID() -> u32 {
        initialize_display();
        a4d_skylight::main_connection_id()
    }

    #[allow(unsafe_code)]
    #[unsafe(no_mangle)]
    pub extern "C" fn _SLSDefaultConnection() -> u32 {
        SLSMainConnectionID()
    }

    #[allow(unsafe_code)]
    #[unsafe(no_mangle)]
    pub extern "C" fn SLSServerIsConnected() -> i32 {
        initialize_display();
        1
    }
}

// The framework supplies a writable path buffer and uses the result before
// the caller's storage expires.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
unsafe extern "C" fn a4d_skylight_backing_path(
    pid: u32,
    wid: u32,
    result: *mut u8,
    capacity: usize,
) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let path = a4d_base::darling_host_path(&a4d_base::backing_path(pid, wid));
    let bytes = path.as_os_str().as_bytes();
    if result.is_null() || bytes.len() >= capacity {
        return false;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), result, bytes.len());
        result.add(bytes.len()).write(0);
    }
    true
}
