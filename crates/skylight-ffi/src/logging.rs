use std::sync::OnceLock;

static DISPATCH: OnceLock<tracing::Dispatch> = OnceLock::new();

pub(crate) fn with_logging<T>(operation: impl FnOnce() -> T) -> T {
    let dispatch = DISPATCH.get_or_init(|| {
        a4d_logging::dispatch(
            "A4D_SKYLIGHT_LOG_FILE",
            &[std::path::PathBuf::from(format!(
                "/tmp/aqua4darling-skylight-{}.log",
                std::process::id(),
            ))],
        )
    });
    // SkyLight runs inside another app's process and must leave its subscriber alone.
    tracing::dispatcher::with_default(dispatch, operation)
}
