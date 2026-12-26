//! Apple's routines about the menu bar and its status items.

mod helpers;

use sugarplum_models::{AppearanceTheme, DisplayUuid, ReturnCode};
use sugarplum_skylight_protocol::replies::ArrayReply;
use sugarplum_skylight_protocol::status_bar::{
    CopySystemStatusBarMetrics, GetMenuBarUsesRTLLayoutOnDisplayLegacy, MenuBarExists,
    MenuBarExistsReply, PreferredPositionReply, StatusBarCall,
    SystemStatusBarGetWindowPreferredPosition, status_bar_metrics,
};

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome, run};

pub(super) fn status_bar_call<B: Backings>(
    call: StatusBarCall,
    cx: &mut Cx<'_, B>,
) -> Option<Vec<u8>> {
    match call {
        StatusBarCall::PreferredPosition(request) => run(request, cx),
        StatusBarCall::MenuBarExists(request) => run(request, cx),
        StatusBarCall::UsesRtlLayout(request) => run(request, cx),
        StatusBarCall::Metrics(request) => run(request, cx),
    }
}

/// As the item was registered with it.
impl Handler for SystemStatusBarGetWindowPreferredPosition {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let item = cx
            .server
            .find_window(self.wid)
            .and_then(|win| cx.server.status_item(win.key()))
            .ok_or(ReturnCode::CG_ILLEGAL_ARGUMENT)?;
        Ok(PreferredPositionReply {
            position: item.preferred_position,
        })
    }
}

/// Provisional: Big Sur keeps this for each login session, and it is false until the session's menu bar is there. Here
/// the server draws a bar from the start.
impl Handler for MenuBarExists {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(MenuBarExistsReply { exists: true })
    }
}

impl Handler for GetMenuBarUsesRTLLayoutOnDisplayLegacy {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        self.display
            .uuid()
            .and_then(|display| cx.server.current_space(display))
            .ok_or(ReturnCode::CG_ILLEGAL_ARGUMENT)?;
        Ok(cx.server.menu_bar().rtl)
    }
}

/// Provisional: there is one display, and one appearance until this server has a dark one.
impl Handler for CopySystemStatusBarMetrics {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        let light = AppearanceTheme::LIGHT;
        Ok(ArrayReply::new(status_bar_metrics(
            DisplayUuid::MAIN,
            &[light],
            light,
        )))
    }
}
