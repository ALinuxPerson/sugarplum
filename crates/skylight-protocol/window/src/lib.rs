//! The window routines of Big Sur's WindowServer: creating, shaping and describing windows.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired-2` and `-3`, decoded with
//! `harness/macos-probe/mig-samples.py`) and the disassembly of the server stubs in SkyLight 20G1443. A plain window request
//! is NDR, the window id and some words; its reply is a status and some words. Regions travel out of line in the format of
//! [`sugarplum_skylight_protocol_base::formats::region`]. Every type says which fields are understood and how that is known,
//! and which are recorded constants with their sample counts.

#![forbid(unsafe_code)]

mod appearance;
mod events;
mod helpers;
mod lifetime;
mod lists;
mod ordering;
mod ownership;
mod placement;
mod properties;
mod shape;

use sugarplum_skylight_protocol_base::calls;
use sugarplum_skylight_protocol_transaction::TransactionCommitAsync;

pub use appearance::*;
pub use events::*;
pub use lifetime::*;
pub use lists::*;
pub use ordering::*;
pub use ownership::*;
pub use placement::*;
pub use properties::*;
pub use shape::*;

calls! {
    /// A decoded window routine.
    WindowCall -> WindowReply {
        DeferredOrdering(DoDeferredOrdering),
        Create(CreateWindow),
        Shape(ShapeWindow),
        OpaqueShape(SetWindowOpaqueShape),
        EventShape(SetWindowEventShape),
        ShapeBounds(GetWindowShapeBounds),
        GetTransform(GetWindowTransform),
        SetTransform(SetWindowTransform),
        SetAlpha(SetWindowListAlpha),
        SnappingRects(GetWindowSnappingRects2),
        Terminate(TerminateWindow),
        Order(OrderWindow),
        Commit(TransactionCommitAsync),
        BlockOrdering(BlockWindowOrdering),
        MouseFocus(SetMouseFocusWindow),
        Find(FindWindow),
        RoutingRecords(WindowRoutingRecordsForScreenLocation),
        SetLevel(SetWindowLevel),
        GetLevel(GetWindowLevel),
        SetTags(SetWindowListTags),
        GetTags(GetWindowTags),
        SetEventMask(SetWindowEventMask),
        SetResolution(SetWindowResolution),
        GetResolution(GetWindowResolution),
        SetHasAlpha(SetWindowHasAlpha),
        GetHasAlpha(GetWindowHasAlpha),
        GetDepth(GetWindowDepth),
        IsOrderedIn(WindowIsOrderedIn),
        SetOneShot(SetWindowIsOneShot),
        SetColorProfile(SetWindowColorProfile),
        GetColorProfile(GetWindowColorProfile),
        EnableOcclusion(PackagesEnableWindowOcclusionNotifications),
        MovementGroup(GetWindowMovementGroup),
        AddToMovementGroup(AddWindowToWindowMovementGroup),
        RemoveFromMovementGroup(RemoveWindowFromWindowMovementGroup),
        ClearMovementGroup(ClearWindowMovementGroup),
        OrderingGroup(GetWindowOrderingGroup),
        AddToOrderingGroup(AddWindowToWindowOrderingGroup),
        RemoveFromOrderingGroup(RemoveWindowFromWindowOrderingGroup),
        SetProperty(SetWindowProperty),
        DeleteProperty(DeleteWindowProperty),
        Owner(GetWindowOwner),
        RightHolder(GetWindowRightHolder),
        ManagedDisplay(CopyManagedDisplayForWindow),
        MoveOnSeed(MoveWindowOnMatchingDisplayChangedSeed),
        ShadowParameters(SetWindowShadowParametersWithStretch),
        ActiveShadow(WindowSetActiveShadowLegacy),
        KeyAppearance(SetWindowHasKeyAppearance),
        MainAppearance(SetWindowHasMainAppearance),
        ShadowProperties(WindowSetShadowProperties),
        CornerMask(SetWindowCornerMask),
        SetRegion(SetWindowRegionInline),
        DeleteRegion(DeleteWindowRegion),
        OrderFront(OrderFrontConditionally),
        Reorder(ReorderWindows),
        Constraints(PackagesSetWindowConstraints),
        TrustedForObscuring(WindowSetTrustedForObscuring),
        OnScreenCount(GetOnScreenWindowCount),
        WindowList(GetWindowListWithTags),
    }
}

#[cfg(test)]
mod tests;
