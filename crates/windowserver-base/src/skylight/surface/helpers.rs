//! The check that every surface routine makes.

use sugarplum_models::{ReturnCode, WindowId};

use crate::skylight::handler::Cx;
use crate::{Backings, WindowKey};

/// The window `wid` of the sender, whose surfaces only a client that may change the window may change.
pub(super) fn changeable<B: Backings>(
    wid: WindowId,
    cx: &mut Cx<'_, B>,
) -> Result<WindowKey, ReturnCode> {
    if cx.server.may_change_window(cx.client, cx.pid, wid) {
        return Ok((cx.pid, wid));
    }
    peer_warn!(
        cx.server,
        cx.client,
        "surface of another window",
        cid = cx.client.0,
        pid = cx.pid.0,
        wid = wid.0,
        "surface request for a window the sender may not change"
    );
    Err(ReturnCode::CG_FAILURE)
}
