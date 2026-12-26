//! What is read off the screen: the Dock's place, and what a window snaps to.

use euclid::{Rect, point2, size2};
use sugarplum_models::{
    ConnectionId, Desktop, DesktopRect, DockOrientation, DockReason, WindowId, WindowLevel,
};
use sugarplum_protocol::DockBounds;

use crate::{Backings, Window, WindowServer};

/// Where the Dock is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockPlace {
    /// Its rectangle.
    pub rect: Rect<f32, Desktop>,
    /// Why it is there.
    pub reason: DockReason,
    /// The edge of the display it is at.
    pub orientation: DockOrientation,
}

impl<B: Backings> WindowServer<B> {
    /// Keep where the Dock is, as `client` says it, until that client disconnects.
    pub const fn set_dock_place(&mut self, client: ConnectionId, place: DockPlace) {
        self.dock_place = Some((client, place));
    }

    /// Where the Dock is: what a client said last ([`Self::set_dock_place`]), or else the visible pixels of its window.
    pub fn dock_place(&self) -> DockPlace {
        self.dock_place
            .map_or_else(|| self.visible_dock(), |(_, place)| place)
    }

    /// [`Self::dock_place`] in whole points.
    pub fn dock_bounds(&self) -> DockBounds {
        let DockPlace {
            rect,
            reason,
            orientation,
        } = self.dock_place();
        // A rectangle no display could have, such as one that is not a number, is none.
        let rect = rect.to_box2d().round().try_cast().unwrap_or_default();
        DockBounds {
            rect: DesktopRect::from_box(rect),
            orientation,
            reason,
        }
    }

    /// Where the Dock's window has pixels.
    fn visible_dock(&self) -> DockPlace {
        let desktop = self.config.desktop;
        // The Dock's window can cover the desktop. Only its visible pixels
        // occupy screen space, just as only those pixels receive clicks.
        let bounds = self
            .visible_windows()
            .filter(|win| win.is_dock())
            .filter_map(|win: &Window| win.pixel_bounds(self.backings.pixels(win.key())?, desktop))
            .reduce(|visible, other| visible.union(&other));
        let rect = if let Some(visible) = bounds {
            visible.to_rect().to_f32()
        } else {
            Rect::new(
                point2(0.0, desktop.height as f32),
                size2(desktop.width as f32, 0.0),
            )
        };
        // Big Sur's bottom Dock orientation, with no special reason.
        DockPlace {
            rect,
            orientation: DockOrientation::Bottom,
            reason: DockReason::NONE,
        }
    }

    /// What the window `wid` can snap to while it is resized, front to back: the windows on screen from level 0 up to its own
    /// that are opaque enough and not behind one of the others, then the Dock. `None` if there is no such window.
    ///
    /// Big Sur leaves out more: a window whose app says so in a property (`SLWindowDisallowSnappingTargetKey`), and one of the
    /// same movement group, which this server does not have. It also reports only the visible part of a window that is partly
    /// covered, and only the edges of it that can be seen; here that is the whole frame.
    pub fn snapping_rects(&self, wid: WindowId) -> Option<Vec<DesktopRect>> {
        /// How opaque a window must be to snap to, as on Big Sur.
        const MIN_ALPHA: f32 = 0.2;
        /// The Dock's rectangle counts if both of its sides are longer than this, as on Big Sur.
        const MIN_DOCK_SIDE: u32 = 4;

        let level = self.find_window(wid)?.level;
        let mut rects: Vec<DesktopRect> = Vec::new();
        for win in self.visible_windows().rev() {
            let rect = win.rect();
            if win.wid() != wid
                && (WindowLevel::Normal..=level).contains(&win.level)
                && win.alpha() >= MIN_ALPHA
                && !rect.size.is_empty()
                && !rects
                    .iter()
                    .any(|front| front.to_f64().contains_rect(&rect.to_f64()))
            {
                rects.push(rect);
            }
        }
        let dock = self.dock_bounds().rect;
        if dock.size.width.min(dock.size.height) > MIN_DOCK_SIDE {
            rects.push(dock);
        }
        Some(rects)
    }
}
