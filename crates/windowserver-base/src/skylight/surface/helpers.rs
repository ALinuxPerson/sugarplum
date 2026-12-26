//! The check that every surface routine makes.

use sugarplum_models::{ReturnCode, WindowId};

use crate::skylight::handler::Cx;
use crate::skylight::refusal::{Reason, Refusal};
use crate::{Backings, WindowKey};

/// The window `wid` of the sender, whose surfaces only a client that may change the window may change.
pub(super) fn changeable<B: Backings>(wid: WindowId, cx: &Cx<'_, B>) -> Result<WindowKey, Refusal> {
    if !cx.server.may_change_window(cx.client, cx.pid, wid) {
        return Err(Reason::SurfaceOfOtherWindow(wid).with(ReturnCode::CG_FAILURE));
    }
    Ok((cx.pid, wid))
}

/// The same for a routine that is answered 0 whatever happens. It is not refused, so the warning is given here.
pub(super) fn changeable_or_ignored<B: Backings>(
    wid: WindowId,
    cx: &mut Cx<'_, B>,
) -> Option<WindowKey> {
    let key = changeable(wid, cx).ok();
    if key.is_none() {
        peer_warn!(
            cx.server,
            cx.client,
            "surface of another window",
            cid = cx.client.0,
            pid = cx.pid.0,
            wid = wid.0,
            "surface request for a window the sender may not change"
        );
    }
    key
}
