//! Apple's routine for an app's menu bar.

use sugarplum_models::{ConnectionId, Pid};
use sugarplum_skylight_protocol::menu_bar::SetMenuBars;
use sugarplum_skylight_protocol::window::done;

use crate::mach::Outgoing;
use crate::mach::request::{Answer, reply};
use crate::{Backings, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// `SetMenuBars`.
    pub(crate) fn set_menu_bars(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: &SetMenuBars,
        fx: &mut Outgoing,
    ) -> Answer {
        self.set_menu_bar(client, pid, request.record(), fx);
        self.tell_clients(fx);
        reply(done::<SetMenuBars>())
    }
}
