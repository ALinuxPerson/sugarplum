//! The per-window CoreAnimation surface model behind `SLSAddSurface` and its
//! siblings.
//!
//! On macOS the WindowServer composites a window's surfaces. Dock binds a
//! `CAContext` to one and orders it in. Here a window keeps its surfaces in
//! stacking order, bottom to top, and the renderer draws the ordered-in bound
//! ones above the window's own layer context. The model has no FFI types and is
//! generic over the bound context so it can be tested without CoreAnimation.

use std::time::Duration;
use sugarplum_models::{ContextId, PixelScale, SurfaceId, SurfacePlace};
use sugarplum_sys::darwin::{Point, Rect, Size};

/// Why a surface operation failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The app has no window with this identifier.
    UnknownWindow,
    /// The window has no surface with this identifier.
    UnknownSurface,
    /// The placement or the relative surface is not valid.
    InvalidPlacement,
}

/// One surface of a window.
#[derive(Clone, Debug)]
pub struct Surface<C> {
    /// Its ID, unique within the window.
    pub id: SurfaceId,
    /// Window-relative bounds with a top-left origin, in points.
    pub bounds: Rect,
    /// Whether the app declared it opaque.
    pub opaque: bool,
    /// The scale the app asked for.
    pub resolution: PixelScale,
    /// Whether it is ordered in.
    pub ordered_in: bool,
    /// The `CAContext` identifier given to `SLSBindSurface`, or zero.
    pub target: ContextId,
    /// The bound context, if it has been found.
    pub context: Option<C>,
}

/// The surfaces of one window, bottom to top.
#[derive(Clone, Debug)]
pub struct Surfaces<C> {
    list: Vec<Surface<C>>,
    next_id: SurfaceId,
}

impl<C> Default for Surfaces<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C> Surfaces<C> {
    /// No surfaces.
    pub const fn new() -> Self {
        Self {
            list: Vec::new(),
            next_id: SurfaceId(1),
        }
    }

    /// Whether the window has no surfaces at all.
    pub const fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    fn index(&self, id: SurfaceId) -> Result<usize, Error> {
        self.list
            .iter()
            .position(|surface| surface.id == id)
            .ok_or(Error::UnknownSurface)
    }

    fn get_mut(&mut self, id: SurfaceId) -> Result<&mut Surface<C>, Error> {
        let index = self.index(id)?;
        Ok(&mut self.list[index])
    }

    /// The surface with this ID.
    ///
    /// # Errors
    /// [`Error::UnknownSurface`].
    pub fn get(&self, id: SurfaceId) -> Result<&Surface<C>, Error> {
        self.index(id).map(|index| &self.list[index])
    }

    /// A new surface goes on top, ordered out and empty. Ids are never reused
    /// within the window.
    pub fn add(&mut self) -> SurfaceId {
        let id = self.next_id;
        self.next_id = SurfaceId(id.0.wrapping_add(1).max(1));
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
            resolution: PixelScale::new(1.0),
            ordered_in: false,
            target: ContextId::default(),
            context: None,
        });
        id
    }

    /// Remove a surface and hand back its context for release outside any lock.
    ///
    /// # Errors
    /// [`Error::UnknownSurface`].
    pub fn remove(&mut self, id: SurfaceId) -> Result<Option<C>, Error> {
        let index = self.index(id)?;
        Ok(self.list.remove(index).context)
    }

    /// Set a surface's window-relative bounds.
    ///
    /// # Errors
    /// [`Error::UnknownSurface`].
    pub fn set_bounds(&mut self, id: SurfaceId, bounds: Rect) -> Result<(), Error> {
        self.get_mut(id)?.bounds = bounds;
        Ok(())
    }

    /// Record whether a surface is opaque.
    ///
    /// # Errors
    /// [`Error::UnknownSurface`].
    pub fn set_opaque(&mut self, id: SurfaceId, opaque: bool) -> Result<(), Error> {
        self.get_mut(id)?.opaque = opaque;
        Ok(())
    }

    /// Record a surface's scale.
    ///
    /// # Errors
    /// [`Error::UnknownSurface`].
    pub fn set_resolution(&mut self, id: SurfaceId, resolution: PixelScale) -> Result<(), Error> {
        self.get_mut(id)?.resolution = resolution;
        Ok(())
    }

    /// Bind (or with target 0, unbind) a context. Returns the replaced context.
    ///
    /// # Errors
    /// [`Error::UnknownSurface`].
    pub fn bind(
        &mut self,
        id: SurfaceId,
        target: ContextId,
        context: Option<C>,
    ) -> Result<Option<C>, Error> {
        let surface = self.get_mut(id)?;
        surface.target = target;
        Ok(std::mem::replace(&mut surface.context, context))
    }

    /// Attach a context found late for a target that was bound before it existed.
    pub fn resolve(&mut self, id: SurfaceId, target: ContextId, context: C) -> Option<C> {
        match self.get_mut(id) {
            Ok(surface) if surface.target == target && surface.context.is_none() => {
                surface.context = Some(context);
                None
            }
            _ => Some(context),
        }
    }

    /// Surfaces that name a context the model has not found yet.
    pub fn unresolved(&self) -> Vec<(SurfaceId, ContextId)> {
        self.list
            .iter()
            .filter(|surface| surface.target != ContextId::default() && surface.context.is_none())
            .map(|surface| (surface.id, surface.target))
            .collect()
    }

    /// Put the surface above or below `relative`, or order it out. With
    /// [`SurfaceId::NONE`], above is the top and below is the bottom.
    ///
    /// # Errors
    /// [`Error::UnknownSurface`], or [`Error::InvalidPlacement`] if `relative` is
    /// not one of the window's surfaces.
    pub fn order(
        &mut self,
        id: SurfaceId,
        place: SurfacePlace,
        relative: SurfaceId,
    ) -> Result<(), Error> {
        let index = self.index(id)?;
        if place == SurfacePlace::Out {
            self.list[index].ordered_in = false;
            return Ok(());
        }
        if relative != SurfaceId::NONE && relative != id && self.index(relative).is_err() {
            return Err(Error::InvalidPlacement);
        }
        let mut surface = self.list.remove(index);
        surface.ordered_in = true;
        let position = if relative == SurfaceId::NONE || relative == id {
            // Relative to nothing, or to itself, it keeps its place in the
            // stack unless the placement names an end.
            match (relative == id, place) {
                (true, _) => index,
                (false, SurfacePlace::Above) => self.list.len(),
                (false, _) => 0,
            }
        } else {
            // `relative` was found above and is not the surface just removed.
            let anchor = self.index(relative).unwrap_or(self.list.len());
            if place == SurfacePlace::Above {
                anchor + 1
            } else {
                anchor
            }
        };
        self.list.insert(position, surface);
        Ok(())
    }

    /// Whether any surface is ordered in and bound.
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
    interval: Duration,
}

impl Backoff {
    /// The shortest interval, one frame at 60 Hz.
    pub const MIN: Duration = Duration::from_millis(16);
    /// The longest interval.
    pub const MAX: Duration = Duration::from_millis(1000);

    /// Start at the shortest interval.
    pub const fn new() -> Self {
        Self {
            interval: Self::MIN,
        }
    }

    /// The current interval.
    pub const fn interval(&self) -> Duration {
        self.interval
    }

    /// Return to the shortest interval.
    pub const fn reset(&mut self) {
        self.interval = Self::MIN;
    }

    /// Record a pass and return the next interval.
    pub fn record(&mut self, changed: bool) -> Duration {
        self.interval = if changed {
            Self::MIN
        } else {
            (self.interval * 2).min(Self::MAX)
        };
        self.interval
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

/// Pass counters that report at most once per [`Stats::SUMMARY_INTERVAL`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    passes: u64,
    published: u64,
    skipped: u64,
    /// When the last summary was given, counted like [`Stats::summary`]'s argument.
    reported_at: Duration,
}

/// Totals over one reporting period.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Summary {
    /// Passes run.
    pub passes: u64,
    /// Frames published.
    pub published: u64,
    /// Passes that published nothing.
    pub skipped: u64,
}

impl Stats {
    /// The shortest time between summaries.
    pub const SUMMARY_INTERVAL: Duration = Duration::from_secs(10);

    /// No passes yet.
    pub const fn new() -> Self {
        Self {
            passes: 0,
            published: 0,
            skipped: 0,
            reported_at: Duration::ZERO,
        }
    }

    /// One pass that published `published` frames; a pass publishing none is skipped.
    pub const fn record(&mut self, published: usize) {
        self.passes += 1;
        if published > 0 {
            self.published += published as u64;
        } else {
            self.skipped += 1;
        }
    }

    /// The totals since the last summary, if [`SUMMARY_INTERVAL`](Self::SUMMARY_INTERVAL) has passed. `elapsed` is the
    /// time since the first pass.
    pub fn summary(&mut self, elapsed: Duration) -> Option<Summary> {
        if elapsed.saturating_sub(self.reported_at) < Self::SUMMARY_INTERVAL {
            return None;
        }
        let summary = Summary {
            passes: self.passes,
            published: self.published,
            skipped: self.skipped,
        };
        *self = Self {
            reported_at: elapsed,
            ..Self::new()
        };
        Some(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SurfacePlace::{Above, Below, Out};

    const NONE: SurfaceId = SurfaceId::NONE;

    fn id(value: u32) -> SurfaceId {
        SurfaceId(value)
    }

    fn ids<const N: usize>(values: [u32; N]) -> [SurfaceId; N] {
        values.map(SurfaceId)
    }

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            origin: Point { x, y },
            size: Size { width, height },
        }
    }

    fn order_of(surfaces: &Surfaces<&'static str>) -> Vec<SurfaceId> {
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
        assert_eq!(surfaces.add(), id(1));
        assert_eq!(surfaces.add(), id(2));
        surfaces.remove(id(2)).unwrap();
        assert_eq!(surfaces.add(), id(3));
        assert_eq!(surfaces.remove(id(2)), Err(Error::UnknownSurface));
    }

    #[test]
    fn properties_round_trip() {
        let mut surfaces = stack(1);
        assert_eq!(
            surfaces.get(id(1)).unwrap().resolution,
            PixelScale::new(1.0)
        );
        surfaces
            .set_bounds(id(1), rect(1.0, 2.0, 30.0, 40.0))
            .unwrap();
        surfaces.set_opaque(id(1), true).unwrap();
        surfaces
            .set_resolution(id(1), PixelScale::new(2.0))
            .unwrap();
        let surface = surfaces.get(id(1)).unwrap();
        assert_eq!(surface.bounds, rect(1.0, 2.0, 30.0, 40.0));
        assert!(surface.opaque);
        assert_eq!(surface.resolution, PixelScale::new(2.0));
        assert_eq!(surfaces.set_opaque(id(9), true), Err(Error::UnknownSurface));
        assert!(surfaces.get(id(9)).is_err());
    }

    #[test]
    fn ordering_above_and_below() {
        let mut surfaces = stack(3);
        surfaces.order(id(1), Above, NONE).unwrap();
        assert_eq!(order_of(&surfaces), ids([2, 3, 1]));
        surfaces.order(id(3), Below, NONE).unwrap();
        assert_eq!(order_of(&surfaces), ids([3, 2, 1]));
        surfaces.order(id(1), Above, id(3)).unwrap();
        assert_eq!(order_of(&surfaces), ids([3, 1, 2]));
        surfaces.order(id(2), Below, id(3)).unwrap();
        assert_eq!(order_of(&surfaces), ids([2, 3, 1]));
        assert!(surfaces.get(id(2)).unwrap().ordered_in);
    }

    #[test]
    fn ordering_relative_to_itself_keeps_the_place() {
        let mut surfaces = stack(3);
        surfaces.order(id(2), Above, id(2)).unwrap();
        assert_eq!(order_of(&surfaces), ids([1, 2, 3]));
        assert!(surfaces.get(id(2)).unwrap().ordered_in);
    }

    #[test]
    fn ordering_out_keeps_the_stack_and_bad_requests_fail() {
        let mut surfaces = stack(2);
        surfaces.order(id(1), Above, NONE).unwrap();
        surfaces.order(id(1), Out, NONE).unwrap();
        assert!(!surfaces.get(id(1)).unwrap().ordered_in);
        assert_eq!(order_of(&surfaces), ids([2, 1]));
        assert_eq!(
            surfaces.order(id(1), Above, id(7)),
            Err(Error::InvalidPlacement)
        );
        assert_eq!(
            surfaces.order(id(7), Above, NONE),
            Err(Error::UnknownSurface)
        );
    }

    #[test]
    fn only_ordered_in_bound_surfaces_are_visible() {
        let mut surfaces = stack(3);
        for surface in ids([1, 2, 3]) {
            surfaces.order(surface, Above, NONE).unwrap();
        }
        assert!(!surfaces.has_visible());
        surfaces.bind(id(1), ContextId(11), Some("one")).unwrap();
        surfaces.bind(id(3), ContextId(33), Some("three")).unwrap();
        surfaces.order(id(2), Out, NONE).unwrap();
        surfaces.bind(id(2), ContextId(22), Some("two")).unwrap();
        let visible: Vec<_> = surfaces.visible().map(|surface| surface.id).collect();
        assert_eq!(visible, ids([1, 3]));
        surfaces.order(id(1), Out, NONE).unwrap();
        assert_eq!(surfaces.visible().count(), 1);
        assert!(surfaces.has_visible());
    }

    #[test]
    fn bind_returns_the_replaced_context_and_unbinds() {
        let mut surfaces = stack(1);
        assert_eq!(surfaces.bind(id(1), ContextId(5), Some("a")), Ok(None));
        assert_eq!(surfaces.bind(id(1), ContextId(6), Some("b")), Ok(Some("a")));
        assert_eq!(surfaces.bind(id(1), ContextId(0), None), Ok(Some("b")));
        assert_eq!(surfaces.get(id(1)).unwrap().target, ContextId(0));
        assert_eq!(
            surfaces.bind(id(2), ContextId(1), None),
            Err(Error::UnknownSurface)
        );
    }

    #[test]
    fn unresolved_targets_resolve_once() {
        let mut surfaces = stack(1);
        surfaces.bind(id(1), ContextId(5), None).unwrap();
        assert_eq!(surfaces.unresolved(), [(id(1), ContextId(5))]);
        assert_eq!(
            surfaces.resolve(id(1), ContextId(6), "wrong"),
            Some("wrong")
        );
        assert_eq!(surfaces.resolve(id(1), ContextId(5), "right"), None);
        assert!(surfaces.unresolved().is_empty());
        assert_eq!(
            surfaces.resolve(id(1), ContextId(5), "again"),
            Some("again")
        );
    }

    #[test]
    fn remove_and_take_hand_back_contexts() {
        let mut surfaces = stack(2);
        surfaces.bind(id(1), ContextId(1), Some("a")).unwrap();
        surfaces.bind(id(2), ContextId(2), Some("b")).unwrap();
        assert_eq!(surfaces.remove(id(1)), Ok(Some("a")));
        assert_eq!(surfaces.take_contexts(), ["b"]);
        assert!(!surfaces.is_empty());
    }

    #[test]
    fn backoff_doubles_to_the_cap_and_resets_on_change() {
        let mut backoff = Backoff::new();
        assert_eq!(backoff.interval(), Duration::from_millis(16));
        let steps: Vec<_> = (0..8).map(|_| backoff.record(false)).collect();
        assert_eq!(
            steps,
            [32, 64, 128, 256, 512, 1000, 1000, 1000].map(Duration::from_millis)
        );
        assert_eq!(backoff.record(true), Duration::from_millis(16));
        backoff.record(false);
        backoff.reset();
        assert_eq!(backoff.interval(), Duration::from_millis(16));
    }

    #[test]
    fn stats_summarize_at_most_every_ten_seconds() {
        let mut stats = Stats::new();
        stats.record(0);
        stats.record(2);
        assert_eq!(stats.summary(Duration::from_millis(9_999)), None);
        assert_eq!(
            stats.summary(Duration::from_millis(10_000)),
            Some(Summary {
                passes: 2,
                published: 2,
                skipped: 1
            })
        );
        stats.record(0);
        assert_eq!(stats.summary(Duration::from_millis(19_999)), None);
        assert_eq!(
            stats.summary(Duration::from_millis(20_000)),
            Some(Summary {
                passes: 1,
                published: 0,
                skipped: 1
            })
        );
    }
}
