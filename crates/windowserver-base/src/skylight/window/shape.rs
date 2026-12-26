//! The shape of a window, and the regions of it that have a meaning of their own.

use sugarplum_models::{DesktopPoint, DesktopRect};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::window::{
    DeleteWindowRegion, GetWindowShapeBounds, SetWindowCornerMask, SetWindowEventShape,
    SetWindowOpaqueShape, SetWindowRegionInline, ShapeBoundsReply, ShapeWindow,
};

use crate::limits::{MAX_BLOB_BYTES, MAX_NAMED_REGIONS_PER_WINDOW};
use crate::skylight::handler::{Answer, Cx};
use crate::skylight::refusal::Reason;
use crate::skylight::window::handler::{WindowHandler, on_window, stored};
use crate::skylight::window::helpers::over_shape_limit;
use crate::{Backings, Window, WindowKey};

/// The region is in window coordinates (every recorded Calculator region starts at 0 0): a shape sets the size and keeps the
/// origin, which `MoveWindowOnMatchingDisplayChangedSeed` sets.
impl WindowHandler for ShapeWindow {
    on_window!(Change, Answered);

    fn over_limit<B: Backings>(&self, _: WindowKey, _: &Cx<'_, B>) -> Option<&'static str> {
        over_shape_limit(&self.shape)
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        // The frame the shape would have at the window's current origin: window-local points to desktop points.
        let origin = cx
            .server
            .window(key)
            .map_or_else(DesktopPoint::default, |win| win.rect().origin);
        // A corner that does not fit in desktop points is refused as bad arguments, changing nothing.
        let rect = match self.shape.bounds() {
            None => DesktopRect::default(),
            Some(bounds) => DesktopRect::from_window_box(bounds, origin)
                .ok_or(Reason::ShapeOffDesktop(self.wid).with(MigError::BadArguments))?,
        };
        cx.server.resize_window(key, rect.size, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

impl WindowHandler for GetWindowShapeBounds {
    on_window!(Read, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let rect = win.map(Window::rect).unwrap_or_default();
        Ok(ShapeBoundsReply { rect })
    }
}

impl WindowHandler for SetWindowRegionInline {
    on_window!(Change, Answered);

    fn over_limit<B: Backings>(&self, key: WindowKey, cx: &Cx<'_, B>) -> Option<&'static str> {
        let set = cx.server.window(key).map(|win| &win.attributes);
        let new = set.is_none_or(|set| !set.regions.contains_key(&self.name));
        let held = set.map_or(0, |set| set.regions.len());
        if self.region.encode().len() > MAX_BLOB_BYTES {
            Some("region bytes")
        } else if new && held >= MAX_NAMED_REGIONS_PER_WINDOW {
            Some("named regions per window")
        } else {
            None
        }
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_on_window(key, |attributes| {
            attributes.regions.insert(self.name, self.region);
        });
        Ok(())
    }
}

impl WindowHandler for DeleteWindowRegion {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_on_window(key, |attributes| {
            attributes.regions.remove(&self.name);
        });
        Ok(())
    }
}

stored! {
    SetWindowOpaqueShape => |held, sent| held.opaque_shape = sent.shape, limit over_shape_limit(&sent.shape);
    SetWindowEventShape => |held, sent| held.event_shape = sent.shape, limit over_shape_limit(&sent.shape);
    SetWindowCornerMask => |held, sent| held.corner_mask = Some((sent.parameters, sent.mask)), limit {
        let bytes = sent.parameters.len().saturating_add(sent.mask.len());
        (bytes > MAX_BLOB_BYTES).then_some("corner mask bytes")
    };
}
