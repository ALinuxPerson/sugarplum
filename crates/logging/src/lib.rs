//! Console and file output for the Rust runtime components.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use tracing::Dispatch;
use tracing_subscriber::{EnvFilter, fmt, fmt::writer::MakeWriterExt, util};

/// Install the process subscriber and forward dependencies' `log` events to it.
pub fn init(path: &Path) -> Result<(), util::TryInitError> {
    use tracing_subscriber::util::SubscriberInitExt;
    dispatch(path).try_init()
}

/// Build a subscriber that writes to stderr and appends to the file at `path`.
pub fn dispatch(path: &Path) -> Dispatch {
    let mut failure = None;
    let file = match open_log(path) {
        Ok(file) => Some(file),
        Err(error) => {
            failure = Some(error);
            None
        }
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let subscriber = fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(io::stderr);
    if let Some(file) = file {
        return Dispatch::new(subscriber.with_writer(io::stderr.and(file)).finish());
    }

    let dispatch = Dispatch::new(subscriber.finish());
    if let Some(error) = failure {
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
