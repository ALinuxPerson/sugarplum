//! Every environment variable the Rust crates read, as a typed value.
//!
//! The functions read the process environment, which tests replace with
//! [`with_vars`]. What the variables mean is in `docs/ENVIRONMENT_VARIABLES.md`.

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
            parse($crate::env::var($constant))
        }
    )*};
}

thread_local! {
    /// The variables this thread sees instead of the process environment.
    static OVERRIDES: RefCell<Option<Vec<(String, OsString)>>> = const { RefCell::new(None) };
}

/// Run `body` with `vars` as the whole environment this module sees, so that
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
        /// in `sugarplum-mig` replays. Unset, the test is skipped.
        MIG_RECORDINGS = "SUGARPLUM_HARNESS_MIG_RECORDINGS" => fn mig_recordings -> Option<PathBuf> = path;
    }
}

/// SkyLight's variables.
pub mod skylight {
    use super::{OsString, PathBuf, path};

    variables! {
        /// The compositor socket SkyLight connects to.
        WINDOWSERVER_SOCK = "SUGARPLUM_SKYLIGHT_WINDOWSERVER_SOCK"
            => fn windowserver_sock -> Option<PathBuf> = path;
        /// SkyLight's log file.
        LOG_FILE = "SUGARPLUM_SKYLIGHT_LOG_FILE" => fn log_file -> Option<PathBuf> = path;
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

    /// The keyboard layout WindowServer announces. Clap reads it, so it has no
    /// function here.
    pub const KEYBOARD_LAYOUT: &str = "SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT";

    /// The backing pixel scale (1 or 2) WindowServer exposes. Clap reads it, so
    /// it has no function here.
    pub const SCALE: &str = "SUGARPLUM_WINDOWSERVER_SCALE";

    variables! {
        /// WindowServer's log file.
        LOG_FILE = "SUGARPLUM_WINDOWSERVER_LOG_FILE" => fn log_file -> Option<PathBuf> = path;
    }
}

/// The system's XKB variables.
pub mod xkb {
    use super::OsString;

    /// Text that is not blank. A value that is not UTF-8 counts as unset.
    fn text(value: Option<OsString>) -> Option<String> {
        value
            .and_then(|value| value.into_string().ok())
            .filter(|value| !value.trim().is_empty())
    }

    variables! {
        /// The default layout list.
        DEFAULT_LAYOUT = "XKB_DEFAULT_LAYOUT" => fn layouts -> Option<String> = text;
        /// The default variant list.
        DEFAULT_VARIANT = "XKB_DEFAULT_VARIANT" => fn variants -> Option<String> = text;
    }

    /// The defaults as `layout` or `layout:variant`. With a variant, only the
    /// first entry of each list is kept; without one, the layout list is
    /// returned whole.
    #[must_use]
    pub fn default_layout() -> Option<String> {
        fn first_entry(list: &str) -> &str {
            list.split(',').next().unwrap_or("").trim()
        }
        let layout = layouts()?;
        Some(match variants() {
            Some(variant) => format!("{}:{}", first_entry(&layout), first_entry(&variant)),
            None => layout,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn unset_variables_give_defaults() {
        with_vars(&[], || {
            assert_eq!(skylight::windowserver_sock(), None);
            assert_eq!(xkb::default_layout(), None);
            assert_eq!(log_filter(), None);
        });
    }

    #[test]
    fn empty_paths_count_as_unset() {
        with_vars(
            &[(skylight::LOG_FILE, ""), (windowserver::LOG_FILE, "/x/y")],
            || {
                assert_eq!(skylight::log_file(), None);
                assert_eq!(windowserver::log_file().as_deref(), Some(Path::new("/x/y")));
            },
        );
    }

    #[test]
    fn xkb_defaults_join_the_first_variant() {
        let layout = |vars: &[(&str, &str)]| with_vars(vars, xkb::default_layout);
        assert_eq!(
            layout(&[
                (xkb::DEFAULT_LAYOUT, "de,us"),
                (xkb::DEFAULT_VARIANT, "nodeadkeys,"),
            ])
            .as_deref(),
            Some("de:nodeadkeys")
        );
        assert_eq!(
            layout(&[(xkb::DEFAULT_LAYOUT, "de,us")]).as_deref(),
            Some("de,us")
        );
        assert_eq!(layout(&[(xkb::DEFAULT_VARIANT, "intl")]), None);
        assert_eq!(layout(&[(xkb::DEFAULT_LAYOUT, " ")]), None);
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
