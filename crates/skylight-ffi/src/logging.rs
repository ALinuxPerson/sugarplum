use std::sync::OnceLock;

use sugarplum_models::{Pid, paths};

static DISPATCH: OnceLock<tracing::Dispatch> = OnceLock::new();

pub(crate) fn with_logging<T>(operation: impl FnOnce() -> T) -> T {
    let dispatch = DISPATCH.get_or_init(|| {
        // Before the log opens, which would create the directory without the
        // shared mode. A failure shows up as the log's own open error.
        let _ = paths::create_runtime_dirs(paths::runtime_dir().to_darling());
        let log = paths::skylight_log(Pid::current());
        sugarplum_logging::dispatch(log.as_ref())
    });
    // SkyLight runs inside another app's process and must leave its subscriber alone.
    tracing::dispatcher::with_default(dispatch, operation)
}

/// Log that an export was called, name only, under the `sugarplum_skylight_ffi::calls` target at debug.
/// Whether that target is on is asked once, so a call costs one atomic load when it is off.
pub(crate) fn trace_call(symbol: &'static str) {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    let enabled = *ENABLED.get_or_init(|| {
        with_logging(
            || tracing::enabled!(target: "sugarplum_skylight_ffi::calls", tracing::Level::DEBUG),
        )
    });
    if enabled {
        with_logging(|| {
            tracing::debug!(target: "sugarplum_skylight_ffi::calls", symbol, "call");
        });
    }
}
