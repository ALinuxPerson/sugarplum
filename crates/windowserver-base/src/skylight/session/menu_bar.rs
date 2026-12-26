//! Whether the menu bar hides itself.

use sugarplum_skylight_protocol::session::GetMenuBarAutohideEnabled;

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

/// The bar never hides.
impl Handler for GetMenuBarAutohideEnabled {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(false)
    }
}
