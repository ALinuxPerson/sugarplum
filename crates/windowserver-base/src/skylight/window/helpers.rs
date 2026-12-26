//! What the window routines use to answer.

use std::time::Duration;

use euclid::Transform2D;
use sugarplum_models::{ConnectionId, DesktopPoint, ReturnCode, TransformPlacement, WindowLocal};
use sugarplum_skylight_protocol::formats::region::Region;
use sugarplum_skylight_protocol::window::{
    FoundWindow, GetWindowOwnerReply, GetWindowRightHolder, GetWindowRightHolderReply,
    GetWindowTransform, WindowRight, WindowTransformReply,
};

use crate::limits::MAX_BLOB_BYTES;
use crate::skylight::handler::Answer;
use crate::skylight::refusal::Reason;
use crate::{Backings, HitStart, Outgoing, Window, WindowAttributes, WindowKey, WindowServer};

/// The `CreateWindow` flags word of the windows that Big Sur answers have an alpha channel (see its handler).
pub(super) const CREATE_FLAGS_WITH_ALPHA: u32 = 0x94;

impl<B: Backings> WindowServer<B> {
    /// The window at a point that input finds, as the two routines answer it.
    pub(super) fn found_window(&self, point: DesktopPoint, start: HitStart) -> Option<FoundWindow> {
        let hit = self.hit_test(point, start)?;
        Some(FoundWindow {
            wid: hit.wid,
            // Nobody owns the menu bar until an app is in front.
            owner: hit.owner.unwrap_or(ConnectionId(0)),
            point: hit.point,
        })
    }

    /// Store what a client set on a window.
    pub(super) fn set_on_window(
        &mut self,
        key: WindowKey,
        change: impl FnOnce(&mut WindowAttributes),
    ) {
        if let Some(win) = self.scene.get_mut(key) {
            change(&mut win.attributes);
        }
    }

    pub(super) fn change_title(&mut self, key: WindowKey, title: String, fx: &mut Outgoing) {
        self.set_window_title(key, title, fx);
        self.tell_clients(fx);
    }

    /// The windows of the connection `cid`, or all of them for 0, that are ordered in or that are not, front to back.
    pub(super) fn windows_by_order(
        &self,
        cid: ConnectionId,
        ordered_in: bool,
    ) -> impl Iterator<Item = &Window> {
        self.windows_front_to_back()
            .into_iter()
            .filter(move |win| cid == ConnectionId(0) || win.owner() == cid)
            .filter(move |win| win.is_ordered_in() == ordered_in)
    }
}

/// The answer to `GetWindowOwner`. The access bits and the sharing state are the recorded constants
/// (skylight-protocol/windowserver-mig/windows.md, "GetWindowOwner"): no sharing state is kept.
pub(super) const fn window_owner(owner: ConnectionId) -> GetWindowOwnerReply {
    GetWindowOwnerReply {
        owner,
        access: 0x1_0000,
        sharing: 1,
    }
}

/// The answer to `GetWindowRightHolder` for a window of `owner`: no right is ever given to another connection here, so the
/// owner has them all.
pub(super) fn right_holder(
    right: WindowRight,
    holder: ConnectionId,
) -> Answer<GetWindowRightHolder> {
    if !right.is_known() {
        return Err(Reason::NoWindowRight(right).with(ReturnCode::CG_FAILURE));
    }
    Ok(GetWindowRightHolderReply { holder })
}

/// The reply to `GetWindowTransform` for `win`, or for a window at the desktop's origin that has no transforms. A placement
/// that has none is answered with the identity.
pub(super) fn window_transform(
    request: GetWindowTransform,
    win: Option<&Window>,
) -> WindowTransformReply {
    if request.placement == TransformPlacement::MAIN {
        let main = win.map_or_else(Transform2D::identity, Window::main_transform);
        WindowTransformReply::Main(main.cast())
    } else {
        let stored = win.and_then(|win| win.transform(request.placement));
        WindowTransformReply::Stored {
            options: stored.map_or(0, |held| held.options),
            transform: stored.map_or_else(Transform2D::identity, |held| held.transform),
        }
    }
}

/// The limit ([`crate::limits`]) that a shape would pass, if any.
pub(super) fn over_shape_limit(shape: &Region<WindowLocal>) -> Option<&'static str> {
    (shape.encode().len() > MAX_BLOB_BYTES).then_some("shape bytes")
}

/// How long a fade of so many seconds lasts, in whole milliseconds. Over a minute is not a fade, and a NaN is no time.
pub(super) fn fade_duration(seconds: f64) -> Duration {
    let millis = (seconds * 1000.0).round().clamp(0.0, 60_000.0);
    Duration::from_millis(millis as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_lasts_whole_milliseconds_up_to_a_minute() {
        for (seconds, millis) in [
            (0.236, 236),
            (0.2364, 236),
            (0.2366, 237),
            (-1.0, 0),
            (f64::NAN, 0),
            (f64::NEG_INFINITY, 0),
            (60.001, 60_000),
            (f64::INFINITY, 60_000),
        ] {
            assert_eq!(
                fade_duration(seconds),
                Duration::from_millis(millis),
                "{seconds}"
            );
        }
    }
}
