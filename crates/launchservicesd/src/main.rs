use std::path::PathBuf;
use std::process::ExitCode;

#[cfg(target_os = "macos")]
mod service;

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    a4d_logging::init(
        "A4D_LAUNCHSERVICESD_LOG_FILE",
        &[
            PathBuf::from("/var/log/aqua4darling-launchservicesd.log"),
            PathBuf::from("/tmp/aqua4darling-launchservicesd.log"),
        ],
    )?;
    Ok(run())
}

#[cfg(target_os = "macos")]
fn run() -> ExitCode {
    service::run()
}

#[cfg(not(target_os = "macos"))]
fn run() -> ExitCode {
    tracing::error!("launchservicesd requires a Darwin runtime");
    ExitCode::FAILURE
}
