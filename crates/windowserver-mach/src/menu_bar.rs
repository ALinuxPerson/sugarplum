//! Apple's routine for an app's menu bar.

use sugarplum_mig::menu_bar::SetMenuBars;
use sugarplum_mig::window::done;
use sugarplum_models::{ConnectionId, Pid};
use sugarplum_windowserver_base::{Backings, Effects};

use crate::MachWindowServer;
use crate::request::{Answer, reply};

impl<B: Backings> MachWindowServer<B> {
    /// `SetMenuBars`, as the socket path's `MenuBars`.
    pub(super) fn set_menu_bars(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: &SetMenuBars,
        fx: &mut Effects,
    ) -> Answer {
        fx.redraw |= self.server.set_menu_bar(client, pid, request.record(), fx);
        reply(done::<SetMenuBars>())
    }
}
