//! `sugarplum-mach-relay`: registers `com.apple.windowserver.active` and forwards Mach messages to the
//! compositor. It runs as a launchd job, which declares the service, so it checks in rather than registers.

#![forbid(unsafe_code)]

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;

    use sugarplum_mach_relay::relay::{Config, Relay, SERVICE_NAMES};
    use sugarplum_models::Pid;
    use sugarplum_paths as paths;
    use sugarplum_sys::{launch_services, mach};

    let log = paths::relay_log();
    let _guard = match sugarplum_logging::init(log.as_ref()) {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!("could not start logging: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut services = Vec::new();
    for name in SERVICE_NAMES {
        match mach::bootstrap_check_in_service(name) {
            Ok(port) => {
                tracing::info!(%name, port = %port.name(), "checked in");
                services.push(port);
            }
            Err(error) => tracing::error!(%name, %error, "bootstrap check-in failed"),
        }
    }
    if services.is_empty() {
        tracing::error!("no service port: the launchd job must declare MachServices");
        return ExitCode::FAILURE;
    }
    let config = Config::new(paths::relay_socket());
    tracing::info!(socket = %AsRef::<std::path::Path>::as_ref(&config.socket).display(), pid = Pid::current().0, "relay starting");
    let relay = match Relay::new(
        config,
        services,
        Box::new(launch_services::set_front_application),
    ) {
        Ok(relay) => relay,
        Err(error) => {
            tracing::error!(%error, "relay could not start");
            return ExitCode::FAILURE;
        }
    };
    match relay.run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "relay stopped");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("sugarplum-mach-relay runs on macOS, inside Darling");
    std::process::ExitCode::FAILURE
}
