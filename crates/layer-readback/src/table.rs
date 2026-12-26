//! The windows whose layers are read back, and what the tick and the surface pass decide about them. No I/O and no
//! Objective-C: the context of a window (`C`) and its buffer (`B`) are type parameters, so the rules are tested with plain
//! values.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use euclid::Rect;
use sugarplum_models::{
    BufferGeneration, ConnectionId, ContextId, FrameNumber, OrderPlace, PixelSize, Stride,
    SurfaceId, Surfaces, WindowId, WindowLocal,
};

use crate::present::Sent;
use crate::{ACTIVE_FOR, ACTIVE_TICK, IDLE_TICK};

/// The `CAContext` that a surface shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bound<C> {
    /// Its `contextId`.
    pub id: ContextId,
    /// The context, once it was found.
    pub context: Option<C>,
}

/// A window whose layers are read back.
#[derive(Debug)]
pub struct Window<C, B> {
    /// The connection to ask SkyLight about the window with: the one the app added its last surface with.
    cid: ConnectionId,
    /// The app's `CAContext` for the window. A window that only has surfaces has none.
    pub context: Option<C>,
    /// The window's surfaces, and what each shows if the library can draw it.
    surfaces: Surfaces<Option<Bound<C>>>,
    /// The digest of the last drawing without shadows, of a window with surfaces.
    fast: Option<u64>,
    /// Whether the drawing of that digest was drawn with its shadows since.
    complete: bool,
    /// The window's current buffer, until a new context or a new size replaces it.
    pub buffer: Option<B>,
    /// The generation of the current buffer: only ever increases for this window, see [`Table::record`].
    generation: BufferGeneration,
    /// The frames counted so far; only ever increases for this window.
    frames: FrameNumber,
    /// The last frame sent, which the tick sends again until the compositor takes it.
    sent: Option<Sent>,
    /// When the window's pixels last changed (or its context was set), which keeps the tick fast for a while.
    changed_at: Instant,
}

/// What one tick drew of a window, for [`Table::record`].
#[derive(Debug)]
pub struct Drawn<B> {
    /// The buffer made on this tick, if the old one was missing or the wrong size: a new file, so a new generation.
    pub new_buffer: Option<B>,
    /// Whether the pixels differ from the last frame (always so for a new buffer), and a frame is to be sent.
    pub changed: bool,
    /// The buffer's size in pixels.
    pub size: PixelSize,
    /// Bytes per row.
    pub stride: Stride,
}

/// What to do on one tick, from [`Table::begin_tick`].
#[derive(Debug)]
pub struct Begin<C, B> {
    /// Contexts of windows the compositor says are gone. The caller drops them **outside any lock**: releasing a
    /// `CAContext` may call back into SkyLight.
    pub removed: Vec<C>,
    /// The windows to draw: the id, its context and its buffer.
    pub work: Vec<(WindowId, C, Option<B>)>,
}

/// A window with surfaces to draw, from [`Table::surface_work`].
#[derive(Debug)]
pub struct SurfaceWork<C, B> {
    /// The window.
    pub wid: WindowId,
    /// The connection to ask SkyLight about it with.
    pub cid: ConnectionId,
    /// The context of the window itself, which is below its surfaces.
    pub context: Option<C>,
    /// Where each surface is, in points from the top left of the window, and its context, the lowest first.
    pub surfaces: Vec<(Rect<i32, WindowLocal>, C)>,
    /// The window's current buffer.
    pub buffer: Option<B>,
}

/// What a drawing without shadows of a window with surfaces says to do, from [`Table::compare`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compared {
    /// The window looks different: show this drawing.
    Changed,
    /// The window stopped changing: draw it once with its shadows.
    Settled,
    /// The window was already drawn with its shadows and has not changed since.
    Complete,
}

/// The windows by id, and whether a tick is scheduled.
#[derive(Debug)]
pub struct Table<C, B> {
    windows: BTreeMap<WindowId, Window<C, B>>,
    ticking: bool,
}

impl<C, B> Default for Table<C, B> {
    fn default() -> Self {
        Self {
            windows: BTreeMap::new(),
            ticking: false,
        }
    }
}

impl<C: Clone, B: Clone> Table<C, B> {
    /// The window `wid` now reads back `context`. A window that had a context keeps its counters (the next buffer gets
    /// a higher generation, never a repeated one) and loses its buffer and its unacknowledged frame, which belong to the
    /// old context.
    ///
    /// Returns the replaced context, to be dropped outside any lock.
    pub fn set(&mut self, cid: ConnectionId, wid: WindowId, context: C, now: Instant) -> Option<C> {
        let window = self
            .windows
            .entry(wid)
            .or_insert_with(|| Window::new(cid, now));
        window.buffer = None;
        window.sent = None;
        window.changed_at = now;
        window.context.replace(context)
    }

    /// Whether the caller has to schedule the first tick: none is running, and a window needs one.
    pub fn start_tick(&mut self) -> bool {
        let start = !self.ticking && self.windows.values().any(Window::is_ticked);
        self.ticking |= start;
        start
    }

    /// Start a tick: forget the windows in `gone` and say which windows to draw, which are those with a context and no
    /// surface that is shown. With no such window left the tick stops (`ticking` is false, and [`Table::start_tick`] says
    /// when to start one).
    pub fn begin_tick(&mut self, gone: &[WindowId]) -> Begin<C, B> {
        let removed = self.remove(gone);
        let work: Vec<_> = self
            .windows
            .iter()
            .filter(|(_, window)| window.is_ticked())
            .filter_map(|(&wid, window)| {
                Some((wid, window.context.clone()?, window.buffer.clone()))
            })
            .collect();
        self.ticking = !work.is_empty();
        Begin { removed, work }
    }

    /// Forget the windows in `gone`. Returns their contexts, to be dropped outside any lock.
    pub fn remove(&mut self, gone: &[WindowId]) -> Vec<C> {
        gone.iter()
            .filter_map(|wid| self.windows.remove(wid))
            .flat_map(|window| {
                let bound = window.surfaces.as_slice().iter();
                let bound = bound.filter_map(|surface| surface.state.as_ref()?.context.clone());
                window
                    .context
                    .clone()
                    .into_iter()
                    .chain(bound)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// A surface was added to the window `wid`, which may be new to the library.
    pub fn add_surface(&mut self, cid: ConnectionId, wid: WindowId, sid: SurfaceId, now: Instant) {
        let window = self
            .windows
            .entry(wid)
            .or_insert_with(|| Window::new(cid, now));
        window.cid = cid;
        window.surfaces.add(sid, None);
    }

    /// A surface was removed. Returns the context it showed, to be dropped outside any lock.
    pub fn remove_surface(&mut self, wid: WindowId, sid: SurfaceId) -> Option<C> {
        self.windows.get_mut(&wid)?.surfaces.remove(sid)??.context
    }

    /// A surface has these bounds now.
    pub fn set_surface_bounds(
        &mut self,
        wid: WindowId,
        sid: SurfaceId,
        bounds: Rect<i32, WindowLocal>,
    ) {
        let window = self.windows.get_mut(&wid);
        if let Some(surface) = window.and_then(|window| window.surfaces.get_mut(sid)) {
            surface.bounds = bounds;
        }
    }

    /// What a surface shows.
    fn surface(&mut self, wid: WindowId, sid: SurfaceId) -> Option<&mut Option<Bound<C>>> {
        let window = self.windows.get_mut(&wid)?;
        Some(&mut window.surfaces.get_mut(sid)?.state)
    }

    /// A surface shows `bound` now, or nothing the library can draw. Returns the context it showed, to be dropped outside any
    /// lock.
    pub fn bind_surface(
        &mut self,
        wid: WindowId,
        sid: SurfaceId,
        bound: Option<Bound<C>>,
    ) -> Option<C> {
        let Some(surface) = self.surface(wid, sid) else {
            return bound?.context;
        };
        std::mem::replace(surface, bound)?.context
    }

    /// The context with this `id`, which a surface was bound to, was found. Returns it if it is not needed any more, to be
    /// dropped outside any lock.
    pub fn resolve_surface(
        &mut self,
        wid: WindowId,
        sid: SurfaceId,
        id: ContextId,
        context: C,
    ) -> Option<C> {
        match self.surface(wid, sid) {
            Some(Some(bound)) if bound.id == id => bound.context.replace(context),
            _ => Some(context),
        }
    }

    /// A surface was ordered.
    pub fn order_surface(
        &mut self,
        wid: WindowId,
        sid: SurfaceId,
        place: OrderPlace,
        relative: SurfaceId,
    ) {
        if let Some(window) = self.windows.get_mut(&wid) {
            window.surfaces.order(sid, place, relative);
        }
    }

    /// The surfaces whose context was not found yet.
    pub fn unresolved(&self) -> Vec<(WindowId, SurfaceId, ContextId)> {
        self.windows
            .iter()
            .flat_map(|(&wid, window)| {
                window
                    .surfaces
                    .as_slice()
                    .iter()
                    .filter_map(move |surface| {
                        let bound = surface.state.as_ref()?;
                        bound
                            .context
                            .is_none()
                            .then_some((wid, surface.id(), bound.id))
                    })
            })
            .collect()
    }

    /// The windows with a surface that is shown, to draw.
    pub fn surface_work(&self) -> Vec<SurfaceWork<C, B>> {
        self.windows
            .iter()
            .filter(|(_, window)| window.shows_surfaces())
            .map(|(&wid, window)| SurfaceWork {
                wid,
                cid: window.cid,
                context: window.context.clone(),
                surfaces: window
                    .shown_surfaces()
                    .rev()
                    .filter_map(|(bounds, bound)| Some((bounds, bound.context.clone()?)))
                    .collect(),
                buffer: window.buffer.clone(),
            })
            .collect()
    }

    /// Say what to do with a drawing without shadows of `wid`, from its `digest` and whether it is in a `new_buffer`.
    ///
    /// It is compared with the last drawing without shadows, not with the frame that is shown: that one may have shadows, and
    /// a window with any would never settle.
    pub fn compare(&mut self, wid: WindowId, digest: u64, new_buffer: bool) -> Compared {
        let Some(window) = self.windows.get_mut(&wid) else {
            return Compared::Complete;
        };
        if window.fast.replace(digest) != Some(digest) || new_buffer {
            window.complete = false;
            return Compared::Changed;
        }
        if std::mem::replace(&mut window.complete, true) {
            Compared::Complete
        } else {
            Compared::Settled
        }
    }

    /// Fold in what was drawn for `wid`, and return the frame to send for it, if any: a new frame if the pixels
    /// changed, else the last frame again if it is not `acknowledged` and has waited [`crate::present::RESEND_AFTER`].
    /// `None` also if the window went in the meantime.
    ///
    /// A new buffer is a new file, and always raises the window's generation first, whatever came before it (an earlier
    /// buffer, another context, a rebuilt bitmap): the compositor remaps a window's file when a frame's size or
    /// generation differs from the last, so a new file with a repeated generation would be read from the old one.
    pub fn record(
        &mut self,
        wid: WindowId,
        drawn: Drawn<B>,
        now: Instant,
        acknowledged: impl Fn(&Sent) -> bool,
    ) -> Option<Sent> {
        let window = self.windows.get_mut(&wid)?;
        if let Some(buffer) = drawn.new_buffer {
            window.generation = window.generation.next();
            window.buffer = Some(buffer);
            window.sent = None;
            window.changed_at = now;
        }
        if drawn.changed {
            window.frames = window.frames.next();
            window.changed_at = now;
            let sent = Sent {
                wid,
                size: drawn.size,
                stride: drawn.stride,
                generation: window.generation,
                frame: window.frames,
                at: now,
            };
            window.sent = Some(sent);
            return Some(sent);
        }
        let sent = window.sent.as_mut()?;
        if sent.due(acknowledged(sent), now) {
            sent.at = now;
            return Some(*sent);
        }
        None
    }
}

impl<C, B> Table<C, B> {
    /// Whether no window is read back.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    /// Whether any window has a surface that is shown.
    #[must_use]
    pub fn shows_surfaces(&self) -> bool {
        self.windows.values().any(Window::shows_surfaces)
    }

    /// Whether the last frame sent of any window with surfaces is not `acknowledged`.
    pub fn surface_frame_waits(&self, acknowledged: impl Fn(&Sent) -> bool) -> bool {
        self.windows
            .values()
            .filter(|window| window.shows_surfaces())
            .any(|window| window.sent.as_ref().is_some_and(|sent| !acknowledged(sent)))
    }

    /// The window `wid`, if it is read back.
    #[must_use]
    pub fn get(&self, wid: WindowId) -> Option<&Window<C, B>> {
        self.windows.get(&wid)
    }

    /// Whether a tick is scheduled.
    #[must_use]
    pub const fn ticking(&self) -> bool {
        self.ticking
    }

    /// How long until the next tick: [`ACTIVE_TICK`] if the pixels of any window that the tick draws changed in the last
    /// [`ACTIVE_FOR`], otherwise [`IDLE_TICK`].
    #[must_use]
    pub fn next_delay(&self, now: Instant) -> Duration {
        if self
            .windows
            .values()
            .filter(|window| window.is_ticked())
            .any(|window| now.saturating_duration_since(window.changed_at) < ACTIVE_FOR)
        {
            ACTIVE_TICK
        } else {
            IDLE_TICK
        }
    }
}

impl<C, B> Window<C, B> {
    fn new(cid: ConnectionId, now: Instant) -> Self {
        Self {
            cid,
            context: None,
            surfaces: Surfaces::default(),
            fast: None,
            complete: false,
            buffer: None,
            generation: BufferGeneration(0),
            frames: FrameNumber(0),
            sent: None,
            changed_at: now,
        }
    }

    /// The surfaces that are ordered in and bound to a context, the topmost first.
    fn shown_surfaces(
        &self,
    ) -> impl DoubleEndedIterator<Item = (Rect<i32, WindowLocal>, &Bound<C>)> {
        let surfaces = self.surfaces.as_slice().iter();
        surfaces
            .filter(|surface| surface.is_ordered_in())
            .filter_map(|surface| Some((surface.bounds, surface.state.as_ref()?)))
    }

    /// Whether a surface is shown, so that the surface pass draws the window and not the tick.
    fn shows_surfaces(&self) -> bool {
        self.shown_surfaces().next().is_some()
    }

    /// Whether the tick draws the window.
    fn is_ticked(&self) -> bool {
        self.context.is_some() && !self.shows_surfaces()
    }

    /// The generation of the current buffer.
    #[must_use]
    pub const fn generation(&self) -> BufferGeneration {
        self.generation
    }

    /// The last frame sent, until a new buffer replaces it.
    #[must_use]
    pub const fn sent(&self) -> Option<&Sent> {
        self.sent.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::present::RESEND_AFTER;

    type TestTable = Table<&'static str, u8>;

    fn drawn(new_buffer: Option<u8>, changed: bool) -> Drawn<u8> {
        Drawn {
            new_buffer,
            changed,
            size: PixelSize::new(4, 4),
            stride: Stride(16),
        }
    }

    const CID: ConnectionId = ConnectionId(5);
    const WID: WindowId = WindowId(7);

    fn never(_: &Sent) -> bool {
        false
    }

    #[test]
    fn generations_and_frames_only_increase_across_new_contexts_and_buffers() {
        let t0 = Instant::now();
        let mut table = TestTable::default();
        table.set(CID, WID, "first", t0);
        let one = table.record(WID, drawn(Some(1), true), t0, never).unwrap();
        assert_eq!(
            (one.generation, one.frame),
            (BufferGeneration(1), FrameNumber(1))
        );
        // A frame of the same buffer counts up.
        let two = table.record(WID, drawn(None, true), t0, never).unwrap();
        assert_eq!(
            (two.generation, two.frame),
            (BufferGeneration(1), FrameNumber(2))
        );
        // The app sets another context for the same window: the entry keeps its counters, so the new buffer is
        // generation 2 (before, it restarted at 1 and the compositor kept the old file mapped) and the frame is 3.
        assert_eq!(table.set(CID, WID, "second", t0), Some("first"));
        assert!(table.get(WID).unwrap().sent().is_none());
        let three = table.record(WID, drawn(Some(2), true), t0, never).unwrap();
        assert_eq!(
            (three.generation, three.frame),
            (BufferGeneration(2), FrameNumber(3))
        );
        // A rebuilt bitmap (a new size) raises it again.
        let four = table.record(WID, drawn(Some(3), true), t0, never).unwrap();
        assert_eq!(
            (four.generation, four.frame),
            (BufferGeneration(3), FrameNumber(4))
        );
        assert_eq!(table.get(WID).unwrap().generation(), BufferGeneration(3));
    }

    #[test]
    fn a_new_buffer_with_nothing_to_send_still_raises_the_generation() {
        // A blank new bitmap is not published, but it is a new file: the next frame must not repeat the old generation.
        let t0 = Instant::now();
        let mut table = TestTable::default();
        table.set(CID, WID, "context", t0);
        let first = table.record(WID, drawn(Some(1), true), t0, never).unwrap();
        assert!(
            table
                .record(WID, drawn(Some(2), false), t0, never)
                .is_none()
        );
        let next = table.record(WID, drawn(None, true), t0, never).unwrap();
        assert!(next.generation > first.generation);
    }

    #[test]
    fn an_unacknowledged_frame_is_sent_again_after_the_resend_delay_until_it_is_acknowledged() {
        let t0 = Instant::now();
        let mut table = TestTable::default();
        table.set(CID, WID, "context", t0);
        let sent = table.record(WID, drawn(Some(1), true), t0, never).unwrap();
        // Unchanged pixels: nothing before the delay, the same frame after it, with the clock restarted.
        assert!(
            table
                .record(WID, drawn(None, false), t0 + RESEND_AFTER / 2, never)
                .is_none()
        );
        let again = table
            .record(WID, drawn(None, false), t0 + RESEND_AFTER, never)
            .unwrap();
        assert_eq!(
            (again.generation, again.frame),
            (sent.generation, sent.frame)
        );
        assert!(
            table
                .record(
                    WID,
                    drawn(None, false),
                    t0 + RESEND_AFTER + RESEND_AFTER / 2,
                    never
                )
                .is_none()
        );
        // Acknowledged: never again.
        assert!(
            table
                .record(WID, drawn(None, false), t0 + RESEND_AFTER * 10, |_| true)
                .is_none()
        );
    }

    #[test]
    fn a_window_the_compositor_says_is_gone_is_dropped_and_never_resent_and_the_tick_stops_with_the_last_window()
     {
        let t0 = Instant::now();
        let mut table = TestTable::default();
        table.set(CID, WindowId(1), "one", t0);
        assert!(table.start_tick(), "the first window starts the tick");
        table.set(CID, WindowId(2), "two", t0);
        assert!(!table.start_tick());
        table.record(WindowId(1), drawn(Some(1), true), t0, never);
        // Window 1 is gone: its context comes back to be dropped outside the lock, and nothing is drawn or sent for it.
        let begin = table.begin_tick(&[WindowId(1), WindowId(99)]);
        assert_eq!(begin.removed, ["one"]);
        assert_eq!(
            begin.work.iter().map(|work| work.0).collect::<Vec<_>>(),
            [WindowId(2)]
        );
        assert!(table.ticking());
        assert!(
            table
                .record(
                    WindowId(1),
                    drawn(None, false),
                    t0 + RESEND_AFTER * 4,
                    never
                )
                .is_none()
        );
        // The last window goes: the tick stops, and the next context starts one again.
        let begin = table.begin_tick(&[WindowId(2)]);
        assert_eq!(begin.removed, ["two"]);
        assert!(begin.work.is_empty());
        assert!(table.is_empty());
        assert!(!table.ticking());
        table.set(CID, WindowId(3), "three", t0);
        assert!(table.start_tick());
        assert!(table.ticking());
    }

    #[test]
    fn a_gone_window_that_comes_back_starts_from_nothing() {
        // `WindowGone` forgets the counters too; a window id the compositor reuses is a new window.
        let t0 = Instant::now();
        let mut table = TestTable::default();
        table.set(CID, WID, "old", t0);
        table.record(WID, drawn(Some(1), true), t0, never);
        table.begin_tick(&[WID]);
        table.set(CID, WID, "new", t0);
        let sent = table.record(WID, drawn(Some(1), true), t0, never).unwrap();
        assert_eq!(
            (sent.generation, sent.frame),
            (BufferGeneration(1), FrameNumber(1))
        );
    }

    #[test]
    fn the_tick_is_fast_for_a_second_after_a_change_and_slow_otherwise() {
        let t0 = Instant::now();
        let mut table = TestTable::default();
        // No window: nothing is changing.
        assert_eq!(table.next_delay(t0), IDLE_TICK);
        table.set(CID, WID, "context", t0);
        // A new context counts as a change.
        assert_eq!(table.next_delay(t0), ACTIVE_TICK);
        assert_eq!(
            table.next_delay(t0 + ACTIVE_FOR - Duration::from_millis(1)),
            ACTIVE_TICK
        );
        assert_eq!(table.next_delay(t0 + ACTIVE_FOR), IDLE_TICK);
        // Unchanged pixels do not extend it; a changed frame does.
        table.record(
            WID,
            drawn(Some(1), true),
            t0 + Duration::from_secs(2),
            |_| true,
        );
        assert_eq!(
            table.next_delay(t0 + Duration::from_secs(2) + ACTIVE_FOR / 2),
            ACTIVE_TICK
        );
        table.record(WID, drawn(None, false), t0 + Duration::from_secs(3), |_| {
            true
        });
        assert_eq!(table.next_delay(t0 + Duration::from_secs(3)), IDLE_TICK);
        // One busy window among idle ones is enough.
        table.set(CID, WindowId(8), "other", t0 + Duration::from_secs(3));
        assert_eq!(table.next_delay(t0 + Duration::from_secs(3)), ACTIVE_TICK);
    }

    /// Add a surface that shows the context `context`, with this number and side, on top of the others.
    fn show(table: &mut TestTable, sid: u32, side: i32, context: Option<&'static str>) {
        let (sid, id) = (SurfaceId(sid), ContextId(sid));
        table.add_surface(CID, WID, sid, Instant::now());
        table.set_surface_bounds(WID, sid, bounds(side));
        table.bind_surface(WID, sid, Some(Bound { id, context }));
        table.order_surface(WID, sid, OrderPlace::Above, SurfaceId::NONE);
    }

    fn bounds(side: i32) -> Rect<i32, WindowLocal> {
        Rect::from_size(euclid::size2(side, side))
    }

    #[test]
    fn a_window_is_drawn_by_the_surface_pass_while_a_surface_is_shown_and_by_the_tick_otherwise() {
        let mut table = TestTable::default();
        // An empty surface and one that shows something else leave the window to the tick.
        table.set(CID, WID, "window", Instant::now());
        table.add_surface(CID, WID, SurfaceId(1), Instant::now());
        table.order_surface(WID, SurfaceId(1), OrderPlace::Above, SurfaceId::NONE);
        assert!(!table.shows_surfaces() && table.start_tick());
        assert_eq!(table.begin_tick(&[]).work.len(), 1);
        assert!(table.surface_work().is_empty());

        show(&mut table, 2, 20, Some("low"));
        show(&mut table, 3, 30, Some("high"));
        assert!(table.begin_tick(&[]).work.is_empty() && !table.start_tick());
        let work = table.surface_work();
        assert_eq!((work[0].wid, work[0].cid), (WID, CID));
        assert_eq!(work[0].context, Some("window"));
        assert_eq!(
            work[0].surfaces,
            [(bounds(20), "low"), (bounds(30), "high")]
        );

        // Ordered out, and unbound: the window goes back to the tick.
        table.order_surface(WID, SurfaceId(2), OrderPlace::Out, SurfaceId::NONE);
        assert_eq!(table.surface_work()[0].surfaces, [(bounds(30), "high")]);
        assert_eq!(table.bind_surface(WID, SurfaceId(3), None), Some("high"));
        assert!(!table.shows_surfaces() && table.start_tick());
    }

    #[test]
    fn a_context_that_is_found_later_is_drawn_from_then_on() {
        let mut table = TestTable::default();
        show(&mut table, 1, 10, None);
        assert_eq!(table.unresolved(), [(WID, SurfaceId(1), ContextId(1))]);
        assert!(table.shows_surfaces() && table.surface_work()[0].surfaces.is_empty());
        let mut resolve =
            |id, context| table.resolve_surface(WID, SurfaceId(1), ContextId(id), context);
        // The surface was bound to another context in the meantime.
        assert_eq!(resolve(2, "other"), Some("other"));
        assert_eq!(resolve(1, "found"), None);
        assert!(table.unresolved().is_empty());
        assert_eq!(table.surface_work()[0].surfaces, [(bounds(10), "found")]);
        assert_eq!(table.remove_surface(WID, SurfaceId(1)), Some("found"));
        let late = table.resolve_surface(WID, SurfaceId(1), ContextId(1), "late");
        assert_eq!(late, Some("late"));
    }

    #[test]
    fn a_gone_window_gives_back_the_contexts_of_its_surfaces() {
        let mut table = TestTable::default();
        table.set(CID, WID, "window", Instant::now());
        show(&mut table, 1, 10, Some("one"));
        show(&mut table, 2, 10, None);
        assert_eq!(table.remove(&[WID]), ["window", "one"]);
        assert!(table.is_empty());
    }

    #[test]
    fn a_window_that_stops_changing_is_drawn_with_its_shadows_once() {
        let mut table = TestTable::default();
        show(&mut table, 1, 10, Some("one"));
        use Compared::{Changed, Complete, Settled};
        let compared = [1, 2, 2, 2, 3, 3].map(|digest| table.compare(WID, digest, false));
        assert_eq!(
            compared,
            [Changed, Changed, Settled, Complete, Changed, Settled]
        );
        // A new buffer has nothing in it yet.
        assert_eq!(table.compare(WID, 3, true), Changed);
        assert_eq!(table.compare(WID, 3, false), Settled);
    }

    #[test]
    fn a_frame_waits_until_it_is_acknowledged() {
        let t0 = Instant::now();
        let mut table = TestTable::default();
        table.set(CID, WindowId(8), "ticked", t0);
        table.record(WindowId(8), drawn(Some(1), true), t0, never);
        show(&mut table, 1, 10, Some("one"));
        assert!(!table.surface_frame_waits(never));
        table.record(WID, drawn(Some(1), true), t0, never);
        assert!(table.surface_frame_waits(never));
        assert!(!table.surface_frame_waits(|_| true));
    }
}
