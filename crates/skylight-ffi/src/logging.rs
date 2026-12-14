use std::sync::OnceLock;

use sugarplum_models::{Pid, paths};

static DISPATCH: OnceLock<tracing::Dispatch> = OnceLock::new();

pub(crate) fn with_logging<T>(operation: impl FnOnce() -> T) -> T {
    let dispatch = DISPATCH.get_or_init(|| {
        // Before the log opens, which would create the directory without the
        // shared mode. A failure shows up as the log's own open error.
        let _ = paths::create_runtime_dirs(paths::runtime_dir().to_darling());
        let log = paths::skylight_log(|name| std::env::var_os(name), Pid::current());
        a4d_logging::dispatch(log.as_ref())
    });
    // SkyLight runs inside another app's process and must leave its subscriber alone.
    tracing::dispatcher::with_default(dispatch, operation)
}
