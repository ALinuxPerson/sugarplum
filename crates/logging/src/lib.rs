//! Console and file output for the Rust runtime components.

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use tracing::Dispatch;
use tracing_subscriber::{EnvFilter, fmt, fmt::writer::MakeWriterExt, util};

/// Install the process subscriber and forward dependencies' `log` events to it.
pub fn init(file_var: &str, default_paths: &[PathBuf]) -> Result<(), util::TryInitError> {
    use tracing_subscriber::util::SubscriberInitExt;
    dispatch(file_var, default_paths).try_init()
}

/// Build a subscriber that appends to the first writable default path.
/// The environment variable named by `file_var` selects a different path when set.
pub fn dispatch(file_var: &str, default_paths: &[PathBuf]) -> Dispatch {
    let selected = env::var_os(file_var)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let paths = selected
        .as_ref()
        .map_or(default_paths, std::slice::from_ref);

    let mut failure = None;
    let file = paths.iter().find_map(|path| match open_log(path) {
        Ok(file) => Some(file),
        Err(error) => {
            failure = Some((path, error));
            None
        }
    });
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let subscriber = fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(io::stderr);
    if let Some(file) = file {
        return Dispatch::new(subscriber.with_writer(io::stderr.and(file)).finish());
    }

    let dispatch = Dispatch::new(subscriber.finish());
    if let Some((path, error)) = failure {
        tracing::dispatcher::with_default(&dispatch, || {
            tracing::warn!(path = %path.display(), %error, "could not open log file");
        });
    }
    dispatch
}

fn open_log(path: &Path) -> io::Result<File> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    OpenOptions::new().create(true).append(true).open(path)
}
