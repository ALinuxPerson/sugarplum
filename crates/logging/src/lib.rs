//! Console and file output for the Rust runtime components.

#![forbid(unsafe_code)]
#![warn(
    missing_docs,
    rustdoc::broken_intra_doc_links,
    clippy::missing_const_for_fn,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::mod_module_files
)]

use std::io;
use std::path::Path;

use sugarplum_models::env;
use tracing::Dispatch;
use tracing_appender::non_blocking::{NonBlockingBuilder, WorkerGuard};
use tracing_appender::rolling::{InitError, RollingFileAppender, Rotation};
use tracing_subscriber::fmt::writer::{BoxMakeWriter, MakeWriterExt};
use tracing_subscriber::{EnvFilter, fmt, util};

/// Writes out the log lines still queued when dropped, so hold it until the
/// process exits.
#[derive(Debug)]
#[must_use = "dropping the guard stops the log file writer"]
pub struct LogGuard {
    _file: Option<WorkerGuard>,
}

/// Install the process subscriber and forward dependencies' `log` events to it.
///
/// The file at `path` is written from a separate thread, which inherits the
/// caller's signal mask. Block any signal that another thread must receive
/// before calling this.
///
/// # Errors
///
/// Returns an error if a subscriber is already installed.
pub fn init(path: &Path) -> Result<LogGuard, util::TryInitError> {
    use tracing_subscriber::util::SubscriberInitExt;

    let mut guard = None;
    let file = open_log(path).map(|file| {
        // Never drop lines, even if the writer falls behind.
        let (writer, worker) = NonBlockingBuilder::default().lossy(false).finish(file);
        guard = Some(worker);
        BoxMakeWriter::new(writer)
    });
    subscriber(path, file).try_init()?;
    Ok(LogGuard { _file: guard })
}

/// Build a subscriber that writes to stderr and appends to the file at `path`.
///
/// Every event reaches the file before the call that logged it returns, so a
/// crash loses no lines.
#[must_use]
pub fn dispatch(path: &Path) -> Dispatch {
    subscriber(path, open_log(path).map(BoxMakeWriter::new))
}

/// Write to stderr and `file`, or to stderr alone with a warning that the file
/// at `path` could not be opened.
fn subscriber(path: &Path, file: Result<BoxMakeWriter, InitError>) -> Dispatch {
    let (file, failure) = match file {
        Ok(file) => (Some(file), None),
        Err(error) => (None, Some(error)),
    };
    let filter = env::log_filter()
        .and_then(|filter| EnvFilter::try_new(filter).ok())
        .unwrap_or_else(|| EnvFilter::new("info"));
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

/// Open `path` for appending, creating its directory if needed.
fn open_log(path: &Path) -> Result<RollingFileAppender, InitError> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    // Without rotation the file name is the prefix alone. A path with no file
    // name leaves it empty, and opening the directory then fails.
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    RollingFileAppender::builder()
        .rotation(Rotation::NEVER)
        .filename_prefix(name)
        .build(directory)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn appends_to_the_exact_path() {
        let root = std::env::temp_dir().join(format!("a4d-logging-{}", std::process::id()));
        let path = root.join("nested").join("component.log");
        for message in ["first", "second"] {
            tracing::dispatcher::with_default(&dispatch(&path), || tracing::info!("{message}"));
        }
        let written = fs::read_to_string(&path).unwrap();
        let names: Vec<_> = fs::read_dir(root.join("nested"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        fs::remove_dir_all(&root).unwrap();
        assert!(written.contains("first") && written.contains("second"));
        assert_eq!(names, ["component.log"]);
    }
}
