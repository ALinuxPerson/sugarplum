//! The windows of a connection.

use sugarplum_models::WindowTags;
use sugarplum_skylight_protocol::connection::{
    GetOnScreenWindowCount, GetWindowListWithTags, GetWindowListWithTagsReply, MAX_LISTED_WINDOWS,
};
use sugarplum_skylight_protocol::replies::WordsReply;

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::{Backings, Window};

/// Any client may ask about any connection; 0 is all of them.
impl Handler for GetOnScreenWindowCount {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let count = cx.server.windows_by_order(self.cid, true).count();
        Ok(WordsReply::new([count as u32]))
    }
}

/// The windows, front to back, whose tags match.
impl Handler for GetWindowListWithTags {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let (any_set, any_clear) = (self.any_set, self.any_clear);
        let windows = cx
            .server
            .windows_by_order(self.cid, self.on_screen)
            // An empty mask takes every window.
            .filter(|win| {
                (any_set == WindowTags::default() || win.tags().intersects(any_set))
                    && (any_clear == WindowTags::default() || !win.tags().contains(any_clear))
            })
            .take(self.max.min(MAX_LISTED_WINDOWS) as usize)
            .map(Window::wid)
            .collect();
        Ok(GetWindowListWithTagsReply { windows })
    }
}
