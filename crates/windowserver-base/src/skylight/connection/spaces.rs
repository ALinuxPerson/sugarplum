//! Which Spaces there are, and which hold windows.

use sugarplum_skylight_protocol::connection::{
    CopySpaces, CopySpacesForWindows, EnsureSpaceSwitchToActiveProcess,
};
use sugarplum_skylight_protocol::replies::ArrayReply;

use crate::Backings;
use crate::skylight::connection::helpers::space_ids;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

impl Handler for CopySpaces {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(ArrayReply::new(space_ids(&cx.server.spaces(self.mask))))
    }
}

impl Handler for CopySpacesForWindows {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let spaces = cx.server.spaces_for_windows(self.mask, &self.windows);
        Ok(ArrayReply::new(space_ids(&spaces)))
    }
}

/// Provisional: nothing is known of what it does beyond the name.
impl Handler for EnsureSpaceSwitchToActiveProcess {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        Ok(())
    }
}
