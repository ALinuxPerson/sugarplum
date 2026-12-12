//! The per-window CoreAnimation surface model behind `SLSAddSurface` and its
//! siblings.
//!
//! On macOS the WindowServer composites a window's surfaces. Dock binds a
//! `CAContext` to one and orders it in. Here a window keeps its surfaces in
//! stacking order, bottom to top, and the renderer draws the ordered-in bound
//! ones above the window's own layer context. The model has no FFI types and is
//! generic over the bound context so it can be tested without CoreAnimation.

use a4d_sys::darwin::{Point, Rect, Size};

/// `place` values of `SLSOrderSurface`.
pub const ORDER_BELOW: i32 = -1;
pub const ORDER_OUT: i32 = 0;
pub const ORDER_ABOVE: i32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The window has no surface with this identifier.
    UnknownSurface,
    /// The placement or the relative surface is not valid.
    InvalidPlacement,
}

#[derive(Clone, Debug)]
pub struct Surface<C> {
    pub id: u32,
    /// Window-relative bounds with a top-left origin, in points.
    pub bounds: Rect,
    pub opaque: bool,
    pub resolution: f64,
    pub ordered_in: bool,
    /// The `CAContext` identifier given to `SLSBindSurface`, or 0.
    pub target: u32,
    pub context: Option<C>,
}

/// The surfaces of one window, bottom to top.
#[derive(Clone, Debug)]
pub struct Surfaces<C> {
    list: Vec<Surface<C>>,
    next_id: u32,
}

impl<C> Default for Surfaces<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C> Surfaces<C> {
    pub const fn new() -> Self {
        Self {
            list: Vec::new(),
            next_id: 1,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    fn index(&self, id: u32) -> Result<usize, Error> {
        self.list
            .iter()
            .position(|surface| surface.id == id)
            .ok_or(Error::UnknownSurface)
    }

    fn get_mut(&mut self, id: u32) -> Result<&mut Surface<C>, Error> {
        let index = self.index(id)?;
        Ok(&mut self.list[index])
    }

    pub fn get(&self, id: u32) -> Result<&Surface<C>, Error> {
        self.index(id).map(|index| &self.list[index])
    }

    /// A new surface goes on top, ordered out and empty. Ids are never reused
    /// within the window.
    pub fn add(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.list.push(Surface {
            id,
            bounds: Rect {
                origin: Point { x: 0.0, y: 0.0 },
                size: Size {
                    width: 0.0,
                    height: 0.0,
                },
            },
            opaque: false,
            resolution: 1.0,
            ordered_in: false,
            target: 0,
            context: None,
        });
        id
    }

    /// Remove a surface and hand back its context for release outside any lock.
    pub fn remove(&mut self, id: u32) -> Result<Option<C>, Error> {
        let index = self.index(id)?;
        Ok(self.list.remove(index).context)
    }

    pub fn set_bounds(&mut self, id: u32, bounds: Rect) -> Result<(), Error> {
        self.get_mut(id)?.bounds = bounds;
        Ok(())
    }

    pub fn set_opaque(&mut self, id: u32, opaque: bool) -> Result<(), Error> {
        self.get_mut(id)?.opaque = opaque;
        Ok(())
    }

    pub fn set_resolution(&mut self, id: u32, resolution: f64) -> Result<(), Error> {
        self.get_mut(id)?.resolution = resolution;
        Ok(())
    }

    /// Bind (or with target 0, unbind) a context. Returns the replaced context.
    pub fn bind(&mut self, id: u32, target: u32, context: Option<C>) -> Result<Option<C>, Error> {
        let surface = self.get_mut(id)?;
        surface.target = target;
        Ok(std::mem::replace(&mut surface.context, context))
    }

    /// Attach a context found late for a target that was bound before it existed.
    pub fn resolve(&mut self, id: u32, target: u32, context: C) -> Option<C> {
        match self.get_mut(id) {
            Ok(surface) if surface.target == target && surface.context.is_none() => {
                surface.context = Some(context);
                None
            }
            _ => Some(context),
        }
    }

    /// Surfaces that name a context the model has not found yet.
    pub fn unresolved(&self) -> Vec<(u32, u32)> {
        self.list
            .iter()
            .filter(|surface| surface.target != 0 && surface.context.is_none())
            .map(|surface| (surface.id, surface.target))
            .collect()
    }

    /// `place` 1 puts the surface above `relative` (0 is the top), -1 below it
    /// (0 is the bottom) and 0 orders it out.
    pub fn order(&mut self, id: u32, place: i32, relative: u32) -> Result<(), Error> {
        let index = self.index(id)?;
        if place == ORDER_OUT {
            self.list[index].ordered_in = false;
            return Ok(());
        }
        if place != ORDER_ABOVE && place != ORDER_BELOW {
            return Err(Error::InvalidPlacement);
        }
        if relative != 0 && relative != id && self.index(relative).is_err() {
            return Err(Error::InvalidPlacement);
        }
        let mut surface = self.list.remove(index);
        surface.ordered_in = true;
        let position = if relative == 0 || relative == id {
            // Relative to nothing, or to itself, it keeps its place in the
            // stack unless the placement names an end.
            match (relative == id, place) {
                (true, _) => index,
                (false, ORDER_ABOVE) => self.list.len(),
                (false, _) => 0,
            }
        } else {
            let anchor = self.index(relative).expect("checked above");
            if place == ORDER_ABOVE {
                anchor + 1
            } else {
                anchor
            }
        };
        self.list.insert(position, surface);
        Ok(())
    }

    pub fn has_visible(&self) -> bool {
        self.list
            .iter()
            .any(|surface| surface.ordered_in && surface.context.is_some())
    }

    /// Ordered-in, bound surfaces from bottom to top.
    pub fn visible(&self) -> impl Iterator<Item = &Surface<C>> {
        self.list
            .iter()
            .filter(|surface| surface.ordered_in && surface.context.is_some())
    }

    /// Take every context out, for release outside any lock.
    pub fn take_contexts(&mut self) -> Vec<C> {
        self.list
            .iter_mut()
            .filter_map(|surface| surface.context.take())
            .collect()
    }
}

/// The observer's interval between passes: it doubles while passes find
/// nothing new and returns to the minimum on a change.
#[derive(Clone, Copy, Debug)]
pub struct Backoff {
    interval_ms: u64,
}

impl Backoff {
    pub const MIN_MS: u64 = 100;
    pub const MAX_MS: u64 = 1000;

    pub const fn new() -> Self {
        Self {
            interval_ms: Self::MIN_MS,
        }
    }

    pub const fn interval_ms(&self) -> u64 {
        self.interval_ms
    }

    pub fn reset(&mut self) {
        self.interval_ms = Self::MIN_MS;
    }

    /// Record a pass and return the next interval.
    pub fn record(&mut self, changed: bool) -> u64 {
        self.interval_ms = if changed {
            Self::MIN_MS
        } else {
            (self.interval_ms * 2).min(Self::MAX_MS)
        };
        self.interval_ms
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

/// Pass counters that report at most once per `SUMMARY_MS`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    passes: u64,
    published: u64,
    skipped: u64,
    reported_at: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Summary {
    pub passes: u64,
    pub published: u64,
    pub skipped: u64,
}

impl Stats {
    pub const SUMMARY_MS: u64 = 10_000;

    pub const fn new() -> Self {
        Self {
            passes: 0,
            published: 0,
            skipped: 0,
            reported_at: 0,
        }
    }

    /// One pass that published `published` frames; a pass publishing none is skipped.
    pub fn record(&mut self, published: usize) {
        self.passes += 1;
        if published > 0 {
            self.published += published as u64;
        } else {
            self.skipped += 1;
        }
    }

    /// The totals since the last summary, if `SUMMARY_MS` has passed by `now_ms`.
    pub fn summary(&mut self, now_ms: u64) -> Option<Summary> {
        if now_ms.saturating_sub(self.reported_at) < Self::SUMMARY_MS {
            return None;
        }
        let summary = Summary {
            passes: self.passes,
            published: self.published,
            skipped: self.skipped,
        };
        *self = Self {
            reported_at: now_ms,
            ..Self::new()
        };
        Some(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            origin: Point { x, y },
            size: Size { width, height },
        }
    }

    fn order_of(surfaces: &Surfaces<&'static str>) -> Vec<u32> {
        surfaces.list.iter().map(|surface| surface.id).collect()
    }

    fn stack(count: usize) -> Surfaces<&'static str> {
        let mut surfaces = Surfaces::new();
        for _ in 0..count {
            surfaces.add();
        }
        surfaces
    }

    #[test]
    fn ids_start_at_one_and_are_not_reused() {
        let mut surfaces: Surfaces<&str> = Surfaces::new();
        assert_eq!(surfaces.add(), 1);
        assert_eq!(surfaces.add(), 2);
        surfaces.remove(2).unwrap();
        assert_eq!(surfaces.add(), 3);
        assert_eq!(surfaces.remove(2), Err(Error::UnknownSurface));
    }

    #[test]
    fn properties_round_trip() {
        let mut surfaces = stack(1);
        assert_eq!(surfaces.get(1).unwrap().resolution, 1.0);
        surfaces.set_bounds(1, rect(1.0, 2.0, 30.0, 40.0)).unwrap();
        surfaces.set_opaque(1, true).unwrap();
        surfaces.set_resolution(1, 2.0).unwrap();
        let surface = surfaces.get(1).unwrap();
        assert_eq!(surface.bounds, rect(1.0, 2.0, 30.0, 40.0));
        assert!(surface.opaque);
        assert_eq!(surface.resolution, 2.0);
        assert_eq!(surfaces.set_opaque(9, true), Err(Error::UnknownSurface));
        assert!(surfaces.get(9).is_err());
    }

    #[test]
    fn ordering_above_and_below() {
        let mut surfaces = stack(3);
        surfaces.order(1, ORDER_ABOVE, 0).unwrap();
        assert_eq!(order_of(&surfaces), [2, 3, 1]);
        surfaces.order(3, ORDER_BELOW, 0).unwrap();
        assert_eq!(order_of(&surfaces), [3, 2, 1]);
        surfaces.order(1, ORDER_ABOVE, 3).unwrap();
        assert_eq!(order_of(&surfaces), [3, 1, 2]);
        surfaces.order(2, ORDER_BELOW, 3).unwrap();
        assert_eq!(order_of(&surfaces), [2, 3, 1]);
        assert!(surfaces.get(2).unwrap().ordered_in);
    }

    #[test]
    fn ordering_relative_to_itself_keeps_the_place() {
        let mut surfaces = stack(3);
        surfaces.order(2, ORDER_ABOVE, 2).unwrap();
        assert_eq!(order_of(&surfaces), [1, 2, 3]);
        assert!(surfaces.get(2).unwrap().ordered_in);
    }

    #[test]
    fn ordering_out_keeps_the_stack_and_bad_requests_fail() {
        let mut surfaces = stack(2);
        surfaces.order(1, ORDER_ABOVE, 0).unwrap();
        surfaces.order(1, ORDER_OUT, 0).unwrap();
        assert!(!surfaces.get(1).unwrap().ordered_in);
        assert_eq!(order_of(&surfaces), [2, 1]);
        assert_eq!(surfaces.order(1, 2, 0), Err(Error::InvalidPlacement));
        assert_eq!(
            surfaces.order(1, ORDER_ABOVE, 7),
            Err(Error::InvalidPlacement)
        );
        assert_eq!(
            surfaces.order(7, ORDER_ABOVE, 0),
            Err(Error::UnknownSurface)
        );
    }

    #[test]
    fn only_ordered_in_bound_surfaces_are_visible() {
        let mut surfaces = stack(3);
        for id in 1..=3 {
            surfaces.order(id, ORDER_ABOVE, 0).unwrap();
        }
        assert!(!surfaces.has_visible());
        surfaces.bind(1, 11, Some("one")).unwrap();
        surfaces.bind(3, 33, Some("three")).unwrap();
        surfaces.order(2, ORDER_OUT, 0).unwrap();
        surfaces.bind(2, 22, Some("two")).unwrap();
        let visible: Vec<_> = surfaces.visible().map(|surface| surface.id).collect();
        assert_eq!(visible, [1, 3]);
        surfaces.order(1, ORDER_OUT, 0).unwrap();
        assert_eq!(surfaces.visible().count(), 1);
        assert!(surfaces.has_visible());
    }

    #[test]
    fn bind_returns_the_replaced_context_and_unbinds() {
        let mut surfaces = stack(1);
        assert_eq!(surfaces.bind(1, 5, Some("a")), Ok(None));
        assert_eq!(surfaces.bind(1, 6, Some("b")), Ok(Some("a")));
        assert_eq!(surfaces.bind(1, 0, None), Ok(Some("b")));
        assert_eq!(surfaces.get(1).unwrap().target, 0);
        assert_eq!(surfaces.bind(2, 1, None), Err(Error::UnknownSurface));
    }

    #[test]
    fn unresolved_targets_resolve_once() {
        let mut surfaces = stack(1);
        surfaces.bind(1, 5, None).unwrap();
        assert_eq!(surfaces.unresolved(), [(1, 5)]);
        assert_eq!(surfaces.resolve(1, 6, "wrong"), Some("wrong"));
        assert_eq!(surfaces.resolve(1, 5, "right"), None);
        assert!(surfaces.unresolved().is_empty());
        assert_eq!(surfaces.resolve(1, 5, "again"), Some("again"));
    }

    #[test]
    fn remove_and_take_hand_back_contexts() {
        let mut surfaces = stack(2);
        surfaces.bind(1, 1, Some("a")).unwrap();
        surfaces.bind(2, 2, Some("b")).unwrap();
        assert_eq!(surfaces.remove(1), Ok(Some("a")));
        assert_eq!(surfaces.take_contexts(), ["b"]);
        assert!(!surfaces.is_empty());
    }

    #[test]
    fn backoff_doubles_to_the_cap_and_resets_on_change() {
        let mut backoff = Backoff::new();
        assert_eq!(backoff.interval_ms(), 100);
        let steps: Vec<u64> = (0..6).map(|_| backoff.record(false)).collect();
        assert_eq!(steps, [200, 400, 800, 1000, 1000, 1000]);
        assert_eq!(backoff.record(true), 100);
        backoff.record(false);
        backoff.reset();
        assert_eq!(backoff.interval_ms(), 100);
    }

    #[test]
    fn stats_summarize_at_most_every_ten_seconds() {
        let mut stats = Stats::new();
        stats.record(0);
        stats.record(2);
        assert_eq!(stats.summary(9_999), None);
        assert_eq!(
            stats.summary(10_000),
            Some(Summary {
                passes: 2,
                published: 2,
                skipped: 1
            })
        );
        stats.record(0);
        assert_eq!(stats.summary(19_999), None);
        assert_eq!(
            stats.summary(20_000),
            Some(Summary {
                passes: 1,
                published: 0,
                skipped: 1
            })
        );
    }
}
