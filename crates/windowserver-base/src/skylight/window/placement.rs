//! Where a window is on the desktop, and what it is placed by and with.

use sugarplum_models::{DesktopRect, DisplayUuid};
use sugarplum_skylight_protocol::window::{
    CopyManagedDisplayForWindow, CopyManagedDisplayForWindowReply, GetWindowMovementGroup,
    GetWindowSnappingRects2, GetWindowSnappingRects2Reply, GetWindowTransform,
    MoveWindowOnMatchingDisplayChangedSeed, MovementGroupReply, PackagesSetWindowConstraints,
    SetWindowTransform, SnappingEdges, SnappingRect,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::window::handler::{WindowHandler, on_window, stored};
use crate::skylight::window::helpers::window_transform;
use crate::{Backings, Window, WindowKey, WindowTransform};

/// For any window of any process. A window that does not exist has the displays and no frame, as on Big Sur.
impl Handler for GetWindowSnappingRects2 {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let snap = |rect| SnappingRect {
            rect,
            edges: SnappingEdges::all(),
        };
        let rects = cx.server.snapping_rects(self.wid);
        let rects = rects.into_iter().flatten().map(snap).collect();
        let desktop = cx.server.desktop();
        let display = DesktopRect::new(0, 0, desktop.width, desktop.height);
        let bounds = cx.server.find_window(self.wid).map(Window::rect);
        Ok(GetWindowSnappingRects2Reply::new(
            &self,
            rects,
            vec![display],
            bounds,
        ))
    }
}

impl WindowHandler for GetWindowTransform {
    on_window!(Read, Answered);

    fn for_menu_bar<B: Backings>(&self, _: &Cx<'_, B>) -> Option<Answer<Self>> {
        // The bar starts at the desktop's origin.
        Some(Ok(window_transform(*self, None)))
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(window_transform(self, cx.server.window(key)))
    }
}

impl WindowHandler for SetWindowTransform {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let transform = WindowTransform {
            options: self.options,
            transform: self.transform,
        };
        let set = cx
            .server
            .scene
            .set_window_transform(key, self.placement, transform);
        match set {
            Ok(changed) => cx.fx.redraw |= changed,
            // Big Sur logs it too, and answers nothing.
            Err(error) => peer_warn!(
                cx.server,
                cx.client,
                "window transform",
                cid = cx.client.0,
                pid = cx.pid.0,
                wid = self.wid.0,
                matrix = ?self.transform.to_array(),
                %error,
                "window transform refused"
            ),
        }
        Ok(())
    }
}

/// Provisional: the group is empty in 206 of 218 recorded replies (`goal27-mig-paired*`); in the other 12 it holds one
/// window, which is not the one asked about in the 6 of them whose region the recording kept (0x49 gives 0x4b, 0x4a gives
/// 0x4c). Which windows join a group is not known, so the answer is the empty group.
impl WindowHandler for GetWindowMovementGroup {
    on_window!(Read, Provisional);

    fn handle<B: Backings>(self, _: WindowKey, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(MovementGroupReply {
            windows: Vec::new(),
        })
    }
}

/// Provisional: all ones in 2 of 2 replies, which reads as "no managed display".
impl WindowHandler for CopyManagedDisplayForWindow {
    on_window!(Read, Provisional);

    fn handle<B: Backings>(self, _: WindowKey, _: &mut Cx<'_, B>) -> Answer<Self> {
        let display = DisplayUuid::from_bytes([0xff; 16]);
        Ok(CopyManagedDisplayForWindowReply { display })
    }
}

impl WindowHandler for MoveWindowOnMatchingDisplayChangedSeed {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        // A seed that is not the current one is of a display configuration that the client has not caught up with.
        let config = cx.server.display();
        let seeds = cx.server.display_description.seeds(config);
        if self.seed == seeds.changed {
            cx.server.move_window(key, self.point, cx.fx);
            cx.server.tell_clients(cx.fx);
        }
        Ok(())
    }
}

stored! {
    PackagesSetWindowConstraints => |held, sent| held.constraints = [
        sent.w0, sent.w1, sent.w2, sent.w3, sent.w4, sent.w5,
        sent.w6, sent.w7, sent.w8, sent.w9, sent.w10, sent.w11,
    ];
}
