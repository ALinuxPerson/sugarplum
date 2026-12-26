//! Apple's routines for the surfaces of a window, which are kept in the session's state. An app's readback
//! library draws what they show into the window's frame.
//!
//! Every handler first checks that the sender may change the window. If it may not, the status is 1000, or 0 from the
//! routines that Apple's server answers so whatever happens.

mod helpers;

use sugarplum_models::{OrderMode, ReturnCode};
use sugarplum_skylight_protocol::surface::{
    AddSurface, AddSurfaceReply, BindSurface, OrderSurface, RemoveAllSurfaces, RemoveSurface,
    SetSurfaceOpacity, SetSurfaceResolution, ShapeSurfaceInline, SurfaceCall,
    SurfaceContent as Asked,
};

use crate::limits::MAX_SURFACES_PER_WINDOW;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome, run};
use crate::skylight::surface::helpers::changeable;
use crate::{Backings, SurfaceContent};

pub(super) fn surface_call<B: Backings>(call: SurfaceCall, cx: &mut Cx<'_, B>) -> Option<Vec<u8>> {
    use SurfaceCall as S;
    match call {
        S::Add(request) => run(request, cx),
        S::Remove(request) => run(request, cx),
        S::RemoveAll(request) => run(request, cx),
        S::Bind(request) => run(request, cx),
        S::Order(request) => run(request, cx),
        S::Shape(request) => run(request, cx),
        S::SetOpacity(request) => run(request, cx),
        S::SetResolution(request) => run(request, cx),
    }
}

impl Handler for AddSurface {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let key = changeable(self.wid, cx)?;
        let window = cx.server.window(key);
        let held = window.map_or(0, |window| window.surfaces().len());
        let added = (held < MAX_SURFACES_PER_WINDOW).then(|| cx.server.add_surface(key));
        let Some(surface) = added.flatten() else {
            peer_warn!(
                cx.server,
                cx.client,
                "surface limit",
                cid = cx.client.0,
                wid = self.wid.0,
                held,
                "surface refused: over a limit"
            );
            return Err(ReturnCode::CG_FAILURE);
        };
        Ok(AddSurfaceReply { surface })
    }
}

/// Big Sur says nothing of a surface that the window does not have.
impl Handler for RemoveSurface {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let key = changeable(self.wid, cx)?;
        cx.server.remove_surface(key, self.surface);
        Ok(())
    }
}

impl Handler for RemoveAllSurfaces {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let key = changeable(self.wid, cx)?;
        cx.server.remove_surfaces(key);
        Ok(())
    }
}

/// The context a surface is bound to need not exist yet: this server cannot tell.
impl Handler for BindSurface {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let key = changeable(self.wid, cx)?;
        let refused = Err(ReturnCode::CG_ILLEGAL_ARGUMENT);
        let content = match self.content {
            Asked::Window(wid) if cx.server.find_window(wid).is_none() => return refused,
            Asked::Window(wid) => SurfaceContent::Window(wid),
            Asked::Display(display) => SurfaceContent::Display(display),
            Asked::LayerContext(context) => SurfaceContent::LayerContext(context),
            Asked::Other { kind, .. } => match kind {
                Asked::NOTHING => SurfaceContent::None,
                Asked::REFUSED => return refused,
                // Big Sur ignores any other number.
                _ => return Ok(()),
            },
        };
        if !cx.server.bind_surface(key, self.surface, content) {
            return refused;
        }
        tracing::debug!(wid = self.wid.0, request = ?self, "surface bound");
        Ok(())
    }
}

/// The status is 0 whatever happens.
impl Handler for OrderSurface {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if let (Ok(key), OrderMode::Place(place)) = (changeable(self.wid, cx), self.place) {
            let ordered = cx
                .server
                .order_surface(key, self.surface, place, self.relative);
            tracing::debug!(wid = self.wid.0, request = ?self, ordered, "surface order");
        }
        Ok(())
    }
}

/// The status is 0 whatever happens.
impl Handler for ShapeSurfaceInline {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if let Ok(key) = changeable(self.wid, cx) {
            cx.server.set_surface_bounds(key, self.surface, self.bounds);
            // The surface is drawn in all of its bounds: no app seen so far sends a shape.
            if let Some(shape) = &self.shape {
                tracing::debug!(wid = self.wid.0, ?shape, "surface shape: not kept");
            }
        }
        Ok(())
    }
}

/// The status is 0 whatever happens.
impl Handler for SetSurfaceOpacity {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if let Ok(key) = changeable(self.wid, cx) {
            cx.server.set_surface_opaque(key, self.surface, self.opaque);
        }
        Ok(())
    }
}

/// The status is 0 whatever happens.
impl Handler for SetSurfaceResolution {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let set = changeable(self.wid, cx).is_ok_and(|key| {
            cx.server
                .set_surface_resolution(key, self.surface, self.resolution)
        });
        tracing::debug!(wid = self.wid.0, request = ?self, set, "surface resolution");
        Ok(())
    }
}
