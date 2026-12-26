//! Apple's routines about the menu bar's status items.

mod helpers;

use sugarplum_models::{AppearanceTheme, DisplayUuid, ReturnCode};
use sugarplum_skylight_protocol::replies::ArrayReply;
use sugarplum_skylight_protocol::status_bar::{
    CopySystemStatusBarMetrics, PreferredPositionReply, StatusBarCall, StatusBarReply,
    SystemStatusBarGetWindowPreferredPosition, status_bar_metrics,
};

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome, dispatch};
use crate::skylight::refusal::{Reason, Refusal};

pub(super) fn status_bar_call<B: Backings>(
    call: StatusBarCall,
    cx: &mut Cx<'_, B>,
) -> Result<StatusBarReply, Refusal> {
    dispatch!(call, cx, StatusBarCall => StatusBarReply {
        PreferredPosition,
        Metrics,
    })
}

/// As the item was registered with it.
impl Handler for SystemStatusBarGetWindowPreferredPosition {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let item = cx
            .server
            .find_window(self.wid)
            .and_then(|win| cx.server.status_item(win.key()))
            .ok_or(Reason::NoStatusItem(self.wid).with(ReturnCode::CG_ILLEGAL_ARGUMENT))?;
        Ok(PreferredPositionReply {
            position: item.preferred_position,
        })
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
