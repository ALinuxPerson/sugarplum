//! The requests about the place of a window.

use euclid::Transform2D;
use sugarplum_models::{
    DesktopPoint, DisplayChangedSeed, TransformPlacement, WindowId, WindowLocal,
};
use sugarplum_skylight_protocol_base::request;

use super::{
    CopyManagedDisplayForWindowReply, GetWindowSnappingRects2Reply, MovementGroupReply,
    WindowTransformReply,
};

request! {
    /// `GetWindowTransform` (29234): the transform from the desktop to a window.
    ///
    /// - **Client:** `SLSGetWindowTransform`.
    /// - **Reply:** [`WindowTransformReply`](super::WindowTransformReply).
    /// - **Samples:** 4.
    #[derive(Copy)]
    GetWindowTransform = 29234 -> WindowTransformReply {
        /// The window.
        wid: WindowId,
        /// Which transform: [`TransformPlacement::MAIN`] in every sample. Any other value is one that
        /// [`SetWindowTransform`] set (`SLSGetWindowTransform` always asks for 0), and the reply is the identity if none is
        /// stored under it.
        placement: TransformPlacement,
    }
}

request! {
    /// `SetWindowTransform` (29233): draw a window scaled, moved or turned without changing its frame.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 92. AppKit animates TextEdit's window with it when it opens it, and slides one.
    ///
    /// The window keeps one transform for each placement. An identity removes it, and one that cannot be inverted is
    /// logged and changes nothing.
    #[derive(Copy)]
    SetWindowTransform = 29233 -> () {
        /// Which of the window's transforms to set: `0x8000000` for the animation of the opening window and `0x8000001` for the
        /// slide.
        placement: TransformPlacement,
        /// Not understood: 0 in every sample. The server gives bit `0x4` a meaning of its own when it combines transforms.
        options: u32,
        /// The window.
        wid: WindowId,
        /// The inverse of what is drawn: it maps a point of the picture to the point of the window that is shown there, both
        /// from the window's top left corner. The opening animation starts at scale 1000 about the window's centre, so the
        /// picture starts at a thousandth of its size.
        transform: Transform2D<f32, WindowLocal, WindowLocal>,
    }
}

request! {
    /// `GetWindowSnappingRects2` (29264): what a window can snap to while it is resized.
    ///
    /// - **Reply:** [`GetWindowSnappingRects2Reply`](super::GetWindowSnappingRects2Reply).
    /// - **Samples:** 4.
    ///
    /// AppKit asks when a live resize starts.
    #[derive(Copy, Eq)]
    GetWindowSnappingRects2 = 29264 -> GetWindowSnappingRects2Reply {
        /// The window that is resized.
        wid: WindowId,
        /// The most rectangles to return: 32 in every sample. The server returns no more than [`MAX_SNAPPING_RECTS`](super::MAX_SNAPPING_RECTS).
        max_rects: u64,
        /// The most displays to return: 4 in every sample. The server returns no more than [`MAX_SNAPPING_RECTS`](super::MAX_SNAPPING_RECTS).
        max_screens: u64,
    }
}

request! {
    /// `GetWindowMovementGroup` (29387): the windows that are attached to a window and move with it.
    ///
    /// - **Reply:** [`MovementGroupReply`](super::MovementGroupReply), or status 1001 for a window that does not exist.
    /// - **Samples:** 218.
    #[derive(Copy)]
    GetWindowMovementGroup = 29387 -> MovementGroupReply {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `AddWindowToWindowMovementGroup` (29390): attach a window to a parent, with which it moves from then on.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 24, and 2 in `goal27-mig-status-items`.
    #[derive(Copy, Eq)]
    AddWindowToWindowMovementGroup = 29390 -> () {
        /// The parent.
        wid: WindowId,
        /// The window to attach.
        member: WindowId,
    }
}

request! {
    /// `RemoveWindowFromWindowMovementGroup` (29391): detach a window from the parent that it moves with.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 16.
    #[derive(Copy, Eq)]
    RemoveWindowFromWindowMovementGroup = 29391 -> () {
        /// The parent.
        wid: WindowId,
        /// The window to detach.
        member: WindowId,
    }
}

request! {
    /// `ClearWindowMovementGroup` (29389): detach every window that moves with a window.
    ///
    /// - **Reply:** none.
    /// - **Samples:** none; the layout is from the stub.
    #[derive(Copy, Eq)]
    ClearWindowMovementGroup = 29389 -> () {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `CopyManagedDisplayForWindow` (29571): the display a window is on.
    ///
    /// - **Reply:** [`CopyManagedDisplayForWindowReply`](super::CopyManagedDisplayForWindowReply).
    /// - **Samples:** 8.
    #[derive(Copy)]
    CopyManagedDisplayForWindow = 29571 -> CopyManagedDisplayForWindowReply {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `MoveWindowOnMatchingDisplayChangedSeed` (29207): move a window if the display configuration has not changed
    /// since `seed`.
    ///
    /// - **Client:** `SLSMoveWindowOnMatchingDisplayChangedSeed`.
    /// - **Request:** the point is two integer words.
    /// - **Reply:** none.
    /// - **Samples:** 76, all with seed 4. The points include `171 157` and `840 60`: after the move to the second the
    ///   window's bounds are `840 60 232 321`.
    ///
    /// The window moves to the point when the seed matches.
    #[derive(Copy, Eq)]
    MoveWindowOnMatchingDisplayChangedSeed = 29207 -> () {
        /// The window.
        wid: WindowId,
        /// Where its top-left corner goes.
        point: DesktopPoint,
        /// The display configuration the point was chosen for.
        seed: DisplayChangedSeed,
    }
}

request! {
    /// `PackagesSetWindowConstraints` (29607): a window's size constraints.
    ///
    /// - **Request:** the window and twelve words that are six little-endian `f64`s in the samples.
    /// - **Reply:** none.
    /// - **Samples:** 44, with values such as `0x406b8000_00000000` (220.0) and `0x40654000_00000000` (170.0).
    ///
    /// The values are probably the minimum and maximum width and height and two more. They are carried as words and
    /// stored.
    #[derive(Copy)]
    PackagesSetWindowConstraints = 29607 -> () {
        /// The window.
        wid: WindowId,
        /// The low word of the first `f64`.
        w0: u32,
        /// The high word of the first `f64`.
        w1: u32,
        /// The low word of the second `f64`.
        w2: u32,
        /// The high word of the second `f64`.
        w3: u32,
        /// The low word of the third `f64`.
        w4: u32,
        /// The high word of the third `f64`.
        w5: u32,
        /// The low word of the fourth `f64`.
        w6: u32,
        /// The high word of the fourth `f64`.
        w7: u32,
        /// The low word of the fifth `f64`.
        w8: u32,
        /// The high word of the fifth `f64`.
        w9: u32,
        /// The low word of the sixth `f64`.
        w10: u32,
        /// The high word of the sixth `f64`.
        w11: u32,
    }
}
