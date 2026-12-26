//! Apple's window routines.
//!
//! A routine about one window implements [`WindowHandler`], which checks that the window is there and that the sender may do
//! what it asks. The handler calls the method of [`WindowServer`](crate::WindowServer) that does it, or reads the window's
//! state. What nothing acts on is stored in the window's [`WindowAttributes`](crate::WindowAttributes), so a getter returns
//! what was set.

mod appearance;
mod events;
mod handler;
mod helpers;
mod lifetime;
mod lists;
mod ordering;
mod ownership;
mod placement;
mod properties;
mod shape;

use sugarplum_skylight_protocol::window::{WindowCall, WindowReply};

use crate::Backings;
use crate::skylight::handler::{Cx, dispatch};
use crate::skylight::refusal::Refusal;

pub(super) fn window_call<B: Backings>(
    call: WindowCall,
    cx: &mut Cx<'_, B>,
) -> Result<WindowReply, Refusal> {
    dispatch!(call, cx, WindowCall => WindowReply {
        SetTags,
        Terminate,
        Order,
        Commit,
        Find,
        RoutingRecords,
        SnappingRects,
        BlockOrdering,
        MouseFocus,
        Create,
        Shape,
        ShapeBounds,
        GetTransform,
        SetTransform,
        SetAlpha,
        SetLevel,
        GetLevel,
        GetTags,
        SetResolution,
        GetResolution,
        SetHasAlpha,
        GetHasAlpha,
        GetDepth,
        IsOrderedIn,
        GetColorProfile,
        EnableOcclusion,
        MovementGroup,
        AddToMovementGroup,
        RemoveFromMovementGroup,
        ClearMovementGroup,
        OrderingGroup,
        AddToOrderingGroup,
        RemoveFromOrderingGroup,
        SetProperty,
        Owner,
        RightHolder,
        ManagedDisplay,
        MoveOnSeed,
        SetRegion,
        DeleteRegion,
        OrderFront,
        DeferredOrdering,
        Reorder,
        DeleteProperty,
        OpaqueShape,
        EventShape,
        ShadowProperties,
        CornerMask,
        SetEventMask,
        SetOneShot,
        SetColorProfile,
        ShadowParameters,
        ActiveShadow,
        KeyAppearance,
        MainAppearance,
        TrustedForObscuring,
        Constraints,
        OnScreenCount,
        WindowList,
    })
}
