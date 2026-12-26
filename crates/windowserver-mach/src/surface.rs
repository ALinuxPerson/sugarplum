//! Apple's routines for the surfaces of a window, which are kept in the session's state. An app's readback
//! library draws what they show into the window's frame.

use sugarplum_models::{ConnectionId, OrderMode, Pid, ReturnCode};
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::surface::{
    AddSurface, AddSurfaceReply, BindSurface, OrderSurface, RemoveAllSurfaces, RemoveSurface,
    SetSurfaceOpacity, SetSurfaceResolution, ShapeSurfaceInline, SurfaceCall,
    SurfaceContent as Asked,
};
use sugarplum_skylight_protocol::window::done;
use sugarplum_windowserver_base::{Backings, SurfaceContent, WindowKey};

use crate::MachWindowServer;
use crate::limits::MAX_SURFACES_PER_WINDOW;

impl<B: Backings> MachWindowServer<B> {
    /// Carry out a surface request and answer it. Only a client that may change the window may change its surfaces. For
    /// anyone else the status is 1000, or 0 from the routines that Apple's server answers so whatever happens.
    pub(super) fn surface_call(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        call: SurfaceCall,
    ) -> Vec<u8> {
        use SurfaceCall as S;
        let (S::Add(AddSurface { wid })
        | S::Remove(RemoveSurface { wid, .. })
        | S::RemoveAll(RemoveAllSurfaces { wid })
        | S::Bind(BindSurface { wid, .. })
        | S::Order(OrderSurface { wid, .. })
        | S::Shape(ShapeSurfaceInline { wid, .. })
        | S::SetOpacity(SetSurfaceOpacity { wid, .. })
        | S::SetResolution(SetSurfaceResolution { wid, .. })) = call;
        let key = (pid, wid);
        let owned = self.server.may_change_window(client, pid, wid);
        if !owned {
            peer_warn!(
                self,
                client,
                "surface of another window",
                cid = client.0,
                pid = pid.0,
                wid = wid.0,
                "surface request for a window the sender may not change"
            );
        }
        match call {
            S::Add(_) if owned => self.add_surface(client, key),
            S::Add(_) => status_reply(AddSurface::ID, ReturnCode::CG_FAILURE),
            // Big Sur says nothing of a surface that the window does not have.
            S::Remove(request) if owned => {
                self.server.remove_surface(key, request.surface);
                done::<RemoveSurface>()
            }
            S::Remove(_) => status_reply(RemoveSurface::ID, ReturnCode::CG_FAILURE),
            S::RemoveAll(_) if owned => {
                self.server.remove_surfaces(key);
                done::<RemoveAllSurfaces>()
            }
            S::RemoveAll(_) => status_reply(RemoveAllSurfaces::ID, ReturnCode::CG_FAILURE),
            S::Bind(request) if owned => self.bind_surface(key, request),
            S::Bind(_) => status_reply(BindSurface::ID, ReturnCode::CG_FAILURE),
            S::Order(request) => {
                if let OrderMode::Place(place) = request.place
                    && owned
                {
                    let ordered =
                        self.server
                            .order_surface(key, request.surface, place, request.relative);
                    tracing::debug!(wid = wid.0, ?request, ordered, "surface order");
                }
                done::<OrderSurface>()
            }
            S::Shape(request) => {
                if owned {
                    self.server
                        .set_surface_bounds(key, request.surface, request.bounds);
                    // The surface is drawn in all of its bounds: no app seen so far sends a shape.
                    if let Some(shape) = &request.shape {
                        tracing::debug!(wid = wid.0, ?shape, "surface shape: not kept");
                    }
                }
                done::<ShapeSurfaceInline>()
            }
            S::SetOpacity(request) => {
                if owned {
                    self.server
                        .set_surface_opaque(key, request.surface, request.opaque);
                }
                done::<SetSurfaceOpacity>()
            }
            S::SetResolution(request) => {
                let set = owned
                    && self
                        .server
                        .set_surface_resolution(key, request.surface, request.resolution);
                tracing::debug!(wid = wid.0, ?request, set, "surface resolution");
                done::<SetSurfaceResolution>()
            }
        }
    }

    /// `AddSurface`.
    fn add_surface(&mut self, client: ConnectionId, key: WindowKey) -> Vec<u8> {
        let window = self.server.window(key);
        let held = window.map_or(0, |window| window.surfaces().len());
        let added = (held < MAX_SURFACES_PER_WINDOW).then(|| self.server.add_surface(key));
        let Some(surface) = added.flatten() else {
            peer_warn!(
                self,
                client,
                "surface limit",
                cid = client.0,
                wid = key.1.0,
                held,
                "surface refused: over a limit"
            );
            return status_reply(AddSurface::ID, ReturnCode::CG_FAILURE);
        };
        ReplyMessage::encode(&AddSurfaceReply { surface })
    }

    /// `BindSurface`. The context a surface is bound to need not exist yet: this server cannot tell.
    fn bind_surface(&mut self, key: WindowKey, request: BindSurface) -> Vec<u8> {
        let refused = status_reply(BindSurface::ID, ReturnCode::CG_ILLEGAL_ARGUMENT);
        let content = match request.content {
            Asked::Window(wid) if self.server.find_window(wid).is_none() => return refused,
            Asked::Window(wid) => SurfaceContent::Window(wid),
            Asked::Display(display) => SurfaceContent::Display(display),
            Asked::LayerContext(context) => SurfaceContent::LayerContext(context),
            Asked::Other { kind, .. } => match kind {
                Asked::NOTHING => SurfaceContent::None,
                Asked::REFUSED => return refused,
                // Big Sur ignores any other number.
                _ => return done::<BindSurface>(),
            },
        };
        if !self.server.bind_surface(key, request.surface, content) {
            return refused;
        }
        tracing::debug!(wid = key.1.0, ?request, "surface bound");
        done::<BindSurface>()
    }
}
