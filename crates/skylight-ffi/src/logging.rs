use std::sync::OnceLock;

static DISPATCH: OnceLock<tracing::Dispatch> = OnceLock::new();

pub(crate) fn with_logging<T>(operation: impl FnOnce() -> T) -> T {
    let dispatch = DISPATCH.get_or_init(|| {
        a4d_logging::dispatch(&[std::path::PathBuf::from(format!(
            "/tmp/aqua4darling-skylight-{}.log",
            std::process::id(),
        ))])
    });
    // SkyLight runs inside another app's process and must leave its subscriber alone.
    tracing::dispatcher::with_default(dispatch, operation)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
unsafe extern "C" fn a4d_skylight_log(level: u8, message: *const std::ffi::c_char) {
    if message.is_null() {
        return;
    }
    // The native bridge supplies a NUL-terminated stack buffer for this call.
    let message = unsafe { std::ffi::CStr::from_ptr(message) }.to_string_lossy();
    let message = message.trim_end_matches(['\r', '\n']);
    with_logging(|| match level {
        0 => tracing::debug!("{message}"),
        1 => tracing::info!("{message}"),
        _ => tracing::warn!("{message}"),
    });
}
