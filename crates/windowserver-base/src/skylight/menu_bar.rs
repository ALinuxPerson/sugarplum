//! Apple's routine for an app's menu bar.

use sugarplum_skylight_protocol::menu_bar::SetMenuBars;

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

impl Handler for SetMenuBars {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server
            .set_menu_bar(cx.client, cx.pid, self.record(), cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}
