//! How Spaces are managed.

use sugarplum_skylight_protocol::session::{GetSpaceManagementMode, GetSpaceManagementModeReply};

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

/// The mode is 1 in every recording.
impl Handler for GetSpaceManagementMode {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(GetSpaceManagementModeReply { mode: 1 })
    }
}
