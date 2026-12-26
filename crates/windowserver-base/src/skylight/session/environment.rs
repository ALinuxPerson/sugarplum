//! What the session is like for every client: its theme, its devices and what the server can do.

use sugarplum_models::{AppearanceTheme, PortHandle};
use sugarplum_skylight_protocol::replies::ArrayReply;
use sugarplum_skylight_protocol::session::{
    CopySessionClientDictionary, GetAppearanceTheme, GetAppearanceThemeReply, GetDebugOptions,
    GetDebugOptionsReply, GetDevices, GetSystemUIHasRTLDirection, GetWindowServerTimebase,
    GetWindowServerTimebaseReply, InitialEnableOfDisplayUpdates, RECORDED_DEVICES,
    ServerMightHaveAcceleration, SessionDeathWatchPort, SessionDeathWatchPortReply, Word,
    session_dictionary,
};

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

/// It has none.
impl Handler for ServerMightHaveAcceleration {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(false)
    }
}

impl Handler for GetAppearanceTheme {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(GetAppearanceThemeReply {
            theme: AppearanceTheme::LIGHT,
        })
    }
}

impl Handler for GetSystemUIHasRTLDirection {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(false)
    }
}

impl Handler for GetWindowServerTimebase {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(GetWindowServerTimebaseReply {
            numerator: 1,
            denominator: 1,
        })
    }
}

/// None is set.
impl Handler for GetDebugOptions {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(GetDebugOptionsReply { options: Word(0) })
    }
}

/// Provisional: the relay's session port dies with the relay, which ends the session here.
impl Handler for SessionDeathWatchPort {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(SessionDeathWatchPortReply {
            port: PortHandle::SESSION,
        })
    }
}

/// Provisional: the Big Sur reference VM's device list, replayed as recorded.
impl Handler for GetDevices {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(ArrayReply::new(RECORDED_DEVICES))
    }
}

/// This server shows windows from the start.
impl Handler for InitialEnableOfDisplayUpdates {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(())
    }
}

/// The server's own session: its user, and the request's audit session and uid, echoed.
impl Handler for CopySessionClientDictionary {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(ArrayReply::new(session_dictionary(
            &self,
            cx.server.session.user(),
        )))
    }
}
