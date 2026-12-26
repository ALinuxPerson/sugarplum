//! Apple's routine for an app's menu bar.

use sugarplum_models::{ConnectionId, Pid};
use sugarplum_skylight_protocol::menu_bar::SetMenuBars;
use sugarplum_skylight_protocol::window::done;
use sugarplum_windowserver_base::Backings;

use crate::request::{Answer, reply};
use crate::{MachWindowServer, Outgoing};

impl<B: Backings> MachWindowServer<B> {
    /// `SetMenuBars`.
    pub(super) fn set_menu_bars(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: &SetMenuBars,
        fx: &mut Outgoing,
    ) -> Answer {
        self.change(fx, |server, effects| {
            server.set_menu_bar(client, pid, request.record(), effects);
        });
        reply(done::<SetMenuBars>())
    }
}
