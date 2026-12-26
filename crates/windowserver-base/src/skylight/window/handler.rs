//! The routines that name one window: what they share before each does its own work.

use sugarplum_models::{ReturnCode, WindowId};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::routine::RequestMessage;

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::{Backings, Window, WindowKey};

/// Which windows a routine may name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    /// Any process's: SkyLight's getters answer for every window.
    Read,
    /// One the sender may change.
    Change,
}

/// Answers a routine that names one window, once the checks that such routines share have passed.
pub(super) trait WindowHandler: RequestMessage {
    /// Which window it may name.
    const ACCESS: Access;
    /// How the routine is answered, for the log.
    const OUTCOME: Outcome;

    /// The window it names.
    fn window(&self) -> WindowId;

    /// The limit ([`crate::limits`]) that the request would pass, if any.
    fn over_limit<B: Backings>(&self, _: WindowKey, _: &Cx<'_, B>) -> Option<&'static str> {
        None
    }

    /// The answer when the window named is the menu bar, which is no window of the state's, but clients ask about it: a press
    /// on the bar and `FindWindow` name it. Only the requests seen for it have one.
    fn for_menu_bar<B: Backings>(&self, _: &Cx<'_, B>) -> Option<Answer<Self>> {
        None
    }

    /// Carry the request out on the window with this key, which exists.
    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self>;
}

/// The start of an implementation of [`WindowHandler`] for a request whose window is its `wid`: which windows it may name, by
/// the name of an [`Access`], and how it is answered, by the name of an [`Outcome`].
macro_rules! on_window {
    ($access:ident, $outcome:ident) => {
        const ACCESS: $crate::skylight::window::handler::Access =
            $crate::skylight::window::handler::Access::$access;
        const OUTCOME: $crate::skylight::handler::Outcome =
            $crate::skylight::handler::Outcome::$outcome;

        fn window(&self) -> sugarplum_models::WindowId {
            self.wid
        }
    };
}
pub(super) use on_window;

impl<R: WindowHandler> Handler for R {
    const OUTCOME: Outcome = <R as WindowHandler>::OUTCOME;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let window = self.window();
        // A window that does not exist, window 0 included, is answered with 1000 and nothing changes.
        let Some(existing) = cx.server.find_window(window).map(Window::key) else {
            if window == WindowId::MENU_BAR
                && let Some(answer) = self.for_menu_bar(cx)
            {
                return answer;
            }
            tracing::debug!(
                pid = cx.pid.0,
                wid = window.0,
                id = R::ID.0,
                "Mach window request for no window"
            );
            return Err(ReturnCode::CG_FAILURE);
        };
        let key = match R::ACCESS {
            // It is read by its number, whoever owns it.
            Access::Read => existing,
            Access::Change if cx.server.may_change_window(cx.client, cx.pid, window) => {
                (cx.pid, window)
            }
            Access::Change => {
                tracing::debug!(
                    pid = cx.pid.0,
                    wid = window.0,
                    "Mach window request for a window the sender does not own"
                );
                return Err(MigError::BadArguments.into());
            }
        };
        if let Some(limit) = self.over_limit(key, cx) {
            peer_warn!(
                cx.server,
                cx.client,
                "window limit",
                cid = cx.client.0,
                pid = cx.pid.0,
                wid = window.0,
                limit,
                "window request refused: over a limit"
            );
            return Err(ReturnCode::CG_FAILURE);
        }
        self.handle(key, cx)
    }
}
