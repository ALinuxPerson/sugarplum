//! The replies to the requests about the session.

mod helpers;
mod impls;

use sugarplum_models::AppearanceTheme;
use sugarplum_skylight_protocol_base::reply;

use super::{GetAppearanceTheme, GetDebugOptions, GetWindowServerTimebase, SessionDeathWatchPort};
use crate::Word;

pub use helpers::*;

reply! {
    /// The reply to [`GetAppearanceTheme`](super::GetAppearanceTheme): the theme.
    ///
    /// - **Layout:** 40 bytes: a status and the theme number.
    /// - **Samples:** 74, and the theme is 0 (light) in all.
    GetAppearanceThemeReply for GetAppearanceTheme, 40 bytes
    status body {
        /// The theme.
        theme: AppearanceTheme,
    }
}

reply! {
    /// The reply to [`GetWindowServerTimebase`](super::GetWindowServerTimebase): the timebase.
    ///
    /// - **Layout:** 44 bytes: a status, then the numerator and the denominator.
    /// - **Samples:** 20, and both are 1 in all, an Intel Mac's timebase.
    GetWindowServerTimebaseReply for GetWindowServerTimebase, 44 bytes
    status body {
        /// `mach_timebase_info.numer`.
        numerator: u32,
        /// `mach_timebase_info.denom`.
        denominator: u32,
    }
}

reply! {
    /// The reply to [`GetDebugOptions`](super::GetDebugOptions): the option bits.
    ///
    /// - **Layout:** 40 bytes: a status and the option word.
    /// - **Samples:** 16, and the word is 0 in all.
    GetDebugOptionsReply for GetDebugOptions, 40 bytes
    status body {
        /// The option bits.
        options: Word,
    }
}

reply! {
    /// The reply to [`SessionDeathWatchPort`](super::SessionDeathWatchPort): the port that dies with the session.
    ///
    /// - **Layout:** 40 bytes, complex: one port descriptor, `MAKE_SEND`.
    /// - **Samples:** 16.
    ///
    /// Big Sur's is a port of the session. The relay's session port dies with the relay, which ends the session here,
    /// so that is what the server names.
    SessionDeathWatchPortReply for SessionDeathWatchPort, 40 bytes
    ports {
        /// The port the client holds a send right to.
        port: MakeSend,
    }
}
