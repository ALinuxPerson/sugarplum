//! Every environment variable the Rust crates read, as a typed value.
//!
//! The functions read the process environment, which tests replace with
//! [`with_vars`]. What the variables mean is in `docs/ENVIRONMENT_VARIABLES.md`.

#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::PathBuf;

/// Declare each variable's name and the function that reads and parses it.
macro_rules! variables {
    ($(
        $(#[$doc:meta])*
        $constant:ident = $name:literal => fn $function:ident -> $type:ty = $parse:expr;
    )*) => {$(
        $(#[$doc])*
        pub const $constant: &str = $name;

        #[doc = concat!("The value of [`", stringify!($constant), "`].")]
        #[must_use]
        pub fn $function() -> $type {
            let parse: fn(Option<OsString>) -> $type = $parse;
            parse($crate::var($constant))
        }
    )*};
}

thread_local! {
    /// The variables this thread sees instead of the process environment.
    static OVERRIDES: RefCell<Option<Vec<(String, OsString)>>> = const { RefCell::new(None) };
}

/// Run `body` with `vars` as the whole environment this crate sees, so that
/// nothing set on the machine leaks into a test. It applies to the calling
/// thread only, and clap still reads the process environment.
pub fn with_vars<T>(vars: &[(&str, &str)], body: impl FnOnce() -> T) -> T {
    struct Restore(Option<Vec<(String, OsString)>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OVERRIDES.set(self.0.take());
        }
    }
    let vars = vars
        .iter()
        .map(|&(name, value)| (name.to_owned(), value.into()))
        .collect();
    let _restore = Restore(OVERRIDES.replace(Some(vars)));
    body()
}

fn var(name: &str) -> Option<OsString> {
    OVERRIDES.with_borrow(|overrides| match overrides {
        Some(vars) => vars
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone()),
        None => std::env::var_os(name),
    })
}

/// A path override. An empty value counts as unset.
fn path(value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|value| !value.is_empty()).map(PathBuf::from)
}

variables! {
    /// The log filter of the Rust components. An empty value is kept, because
    /// the filter treats it differently from an unset one.
    LOG = "SUGARPLUM_LOG" => fn log_filter -> Option<String> =
        |value| value.and_then(|value| value.into_string().ok());
}

/// The variables of the harness that Rust tests read.
pub mod harness {
    use super::{OsString, PathBuf, path};

    variables! {
        /// The directory of recorded WindowServer scenarios (`logs/vm/bigsur/scenarios-20261221`) that the recordings test
        /// in `sugarplum-skylight-protocol` replays. Unset, the test is skipped.
        MIG_RECORDINGS = "SUGARPLUM_HARNESS_MIG_RECORDINGS" => fn mig_recordings -> Option<PathBuf> = path;
    }
}

/// The layer readback library's variables (`sugarplum-layer-readback`, inserted into apps that run on Apple's SkyLight).
pub mod layer_readback {
    use super::{OsString, PathBuf, path};

    variables! {
        /// The compositor socket the library presents frames on.
        SOCKET = "SUGARPLUM_LAYER_READBACK_SOCKET" => fn socket -> Option<PathBuf> = path;
        /// The library's log file.
        LOG_FILE = "SUGARPLUM_LAYER_READBACK_LOG_FILE" => fn log_file -> Option<PathBuf> = path;
    }
}

/// The Mach relay's variables.
pub mod mach_relay {
    use super::{OsString, PathBuf, path};

    variables! {
        /// The compositor socket the relay connects to.
        SOCKET = "SUGARPLUM_MACH_RELAY_SOCKET" => fn socket -> Option<PathBuf> = path;
        /// The relay's log file.
        LOG_FILE = "SUGARPLUM_MACH_RELAY_LOG_FILE" => fn log_file -> Option<PathBuf> = path;
    }
}

/// WindowServer's variables.
pub mod windowserver {
    use super::{OsString, PathBuf, path};

    /// The backing pixel scale (1 or 2) WindowServer exposes. Clap reads it, so
    /// it has no function here.
    pub const SCALE: &str = "SUGARPLUM_WINDOWSERVER_SCALE";

    variables! {
        /// WindowServer's log file.
        LOG_FILE = "SUGARPLUM_WINDOWSERVER_LOG_FILE" => fn log_file -> Option<PathBuf> = path;
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn unset_variables_give_defaults() {
        with_vars(&[], || {
            assert_eq!(layer_readback::socket(), None);
            assert_eq!(log_filter(), None);
        });
    }

    #[test]
    fn empty_paths_count_as_unset() {
        with_vars(
            &[
                (layer_readback::LOG_FILE, ""),
                (windowserver::LOG_FILE, "/x/y"),
            ],
            || {
                assert_eq!(layer_readback::log_file(), None);
                assert_eq!(windowserver::log_file().as_deref(), Some(Path::new("/x/y")));
            },
        );
    }

    #[test]
    fn an_empty_log_filter_is_kept() {
        let filter = with_vars(&[(LOG, "")], log_filter);
        assert_eq!(filter.as_deref(), Some(""));
    }

    #[test]
    fn overrides_nest_and_end_with_their_scope() {
        with_vars(&[(LOG, "outer")], || {
            with_vars(&[(LOG, "inner")], || {
                assert_eq!(log_filter().as_deref(), Some("inner"));
            });
            assert_eq!(log_filter().as_deref(), Some("outer"));
        });
        OVERRIDES.with_borrow(|overrides| assert!(overrides.is_none()));
    }
}
