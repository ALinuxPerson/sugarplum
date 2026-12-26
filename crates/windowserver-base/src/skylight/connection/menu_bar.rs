//! The animation that reveals the menu bar.

use sugarplum_skylight_protocol::connection::InterruptMenuBarReveal;

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

/// The menu bar never hides, so no animation reveals it that could be interrupted.
impl Handler for InterruptMenuBarReveal {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        tracing::debug!("InterruptMenuBarReveal: nothing to interrupt");
        Ok(())
    }
}
