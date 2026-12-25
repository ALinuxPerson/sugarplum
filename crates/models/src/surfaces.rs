//! The surfaces of a window: layers of the window that each show something of their own. The server keeps them, and so does
//! the readback library of the app, which draws them.

use euclid::Rect;

use crate::{OrderPlace, SurfaceId, WindowLocal};

/// One surface of a window, with what whoever keeps it knows of it besides its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Surface<T> {
    id: SurfaceId,
    /// Where it is, in points from the top left of the window. The size is as the app sent it, so it can be negative.
    pub bounds: Rect<i32, WindowLocal>,
    /// What else is known of it.
    pub state: T,
    ordered_in: bool,
}

impl<T> Surface<T> {
    /// Its number, which no other surface of the session has.
    pub const fn id(&self) -> SurfaceId {
        self.id
    }

    /// Whether it is part of what the window shows.
    pub const fn is_ordered_in(&self) -> bool {
        self.ordered_in
    }
}

/// The surfaces of one window, the topmost first. One that is ordered out keeps its place, which means nothing.
#[derive(Clone, Debug)]
pub struct Surfaces<T>(Vec<Surface<T>>);

impl<T> Default for Surfaces<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Surfaces<T> {
    /// All of them, the topmost first.
    pub fn as_slice(&self) -> &[Surface<T>] {
        &self.0
    }

    /// Add a surface that is not ordered in and has no size.
    pub fn add(&mut self, id: SurfaceId, state: T) {
        let surface = Surface {
            id,
            bounds: Rect::default(),
            state,
            ordered_in: false,
        };
        self.0.insert(0, surface);
    }

    /// Remove a surface and return what was known of it, or `None` if there is none with this number.
    pub fn remove(&mut self, id: SurfaceId) -> Option<T> {
        let at = self.0.iter().position(|surface| surface.id == id)?;
        Some(self.0.remove(at).state)
    }

    /// Remove all of them.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// The surface with this number.
    pub fn get_mut(&mut self, id: SurfaceId) -> Option<&mut Surface<T>> {
        self.0.iter_mut().find(|surface| surface.id == id)
    }

    /// Order a surface in, above or below `relative` or all others ([`SurfaceId::NONE`]), or out. Returns whether it was
    /// done: as on Big Sur, nothing changes for a relative surface that is not ordered in, or for [`OrderPlace::Front`].
    pub fn order(&mut self, id: SurfaceId, place: OrderPlace, relative: SurfaceId) -> bool {
        let Some(from) = self.0.iter().position(|surface| surface.id == id) else {
            return false;
        };
        let index = match place {
            OrderPlace::Out => {
                self.0[from].ordered_in = false;
                return true;
            }
            OrderPlace::Front => return false,
            OrderPlace::Above | OrderPlace::Below if relative == id => return false,
            OrderPlace::Above if relative == SurfaceId::NONE => 0,
            OrderPlace::Below if relative == SurfaceId::NONE => self.0.len(),
            OrderPlace::Above | OrderPlace::Below => {
                let beside = |surface: &Surface<T>| surface.id == relative && surface.ordered_in;
                let Some(at) = self.0.iter().position(beside) else {
                    return false;
                };
                at + usize::from(place == OrderPlace::Below)
            }
        };
        let mut surface = self.0.remove(from);
        surface.ordered_in = true;
        self.0.insert(index - usize::from(from < index), surface);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The surfaces that are ordered in, the topmost first.
    fn shown(surfaces: &Surfaces<()>) -> Vec<u32> {
        let shown = surfaces.0.iter().filter(|surface| surface.ordered_in);
        shown.map(|surface| surface.id.0).collect()
    }

    #[test]
    fn a_surface_is_ordered_above_and_below_the_ones_that_are_in() {
        let mut surfaces = Surfaces::default();
        for id in 1..=4 {
            surfaces.add(SurfaceId(id), ());
        }
        assert!(shown(&surfaces).is_empty());
        let mut order =
            |id, place, relative| surfaces.order(SurfaceId(id), place, SurfaceId(relative));
        use OrderPlace::{Above, Below, Front, Out};
        assert!(order(1, Above, 0));
        assert!(order(2, Above, 0));
        assert!(order(3, Below, 0));
        // 4 is not ordered in, 9 does not exist, and a surface has no place against itself or in front.
        assert!(!order(1, Above, 4));
        assert!(!order(9, Above, 0));
        assert!(!order(1, Below, 1));
        assert!(!order(1, Front, 0));
        assert_eq!(shown(&surfaces), [2, 1, 3]);

        let mut order =
            |id, place, relative| surfaces.order(SurfaceId(id), place, SurfaceId(relative));
        assert!(order(4, Below, 2));
        assert!(order(3, Above, 1));
        assert!(order(2, Out, 0));
        assert_eq!(shown(&surfaces), [4, 3, 1]);
        assert!(surfaces.order(SurfaceId(4), Below, SurfaceId(1)));
        assert_eq!(shown(&surfaces), [3, 1, 4]);
        assert!(surfaces.remove(SurfaceId(1)).is_some() && surfaces.remove(SurfaceId(1)).is_none());
        assert_eq!(shown(&surfaces), [3, 4]);
    }
}
