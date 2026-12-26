//! Holding back a connection's window updates.

use sugarplum_ipc::ServerMessage;
use sugarplum_models::PortHandle;
use sugarplum_skylight_protocol::connection::{
    DisableUpdateForConnection, ReenableUpdateForConnectionSync,
};

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

impl Handler for DisableUpdateForConnection {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.app()?;
        app.updates_disabled = app.updates_disabled.saturating_add(1);
        Ok(())
    }
}

/// The client's thread, the main thread of an app, waits until the semaphore it sent is signalled, or for a second. Apple's
/// server signals once the re-enabled update has, as far as we can tell, been shown. Ours does not hold updates back, so
/// there is nothing to wait for and the relay is told at once. Once updates are held back, this must move to after the frame
/// that shows them.
impl Handler for ReenableUpdateForConnectionSync {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.app()?;
        app.updates_disabled = app.updates_disabled.saturating_sub(1);
        if self.semaphore != PortHandle::NULL {
            cx.fx.send(
                cx.client,
                ServerMessage::MachSignal {
                    port: self.semaphore,
                },
            );
        }
        Ok(())
    }
}
