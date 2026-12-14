//! The process-local SkyLight window registry and corresponding IPC updates.

use crate::bitmap::Bitmap;
use crate::surface::{Backoff, Stats, Surfaces};
use crate::{display::DISPLAY, runtime};
use a4d_base::{
    AquaIpcMsg, OP_CREATE, OP_FLUSH, OP_LEVEL, OP_MOVE, OP_ORDER, OP_RELEASE, OP_SHAPE, OP_TITLE,
};
use a4d_sys::cf;
use a4d_sys::darwin::{self, Point, Raw, Rect, Size};
use a4d_sys::objc::Object;
use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, Once, OnceLock};
use std::time::{Duration, Instant};

const WINDOW_LIMIT: usize = 64;
pub const DEFAULT_SIZE: Size = Size {
    width: 240.0,
    height: 320.0,
};
pub const DEFAULT_BOUNDS: Rect = Rect {
    origin: Point { x: 0.0, y: 0.0 },
    size: DEFAULT_SIZE,
};

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    windows: BTreeMap::new(),
    next_id: 100,
    pointer_window: 0,
    pointer: Point { x: 0.0, y: 0.0 },
});
static RENDER_LOCK: Mutex<()> = Mutex::new(());

thread_local! {
    static RENDERING: Cell<bool> = const { Cell::new(false) };
}

struct Registry {
    windows: BTreeMap<u32, Window>,
    next_id: u32,
    pointer_window: u32,
    pointer: Point,
}

struct Window {
    bounds: Rect,
    menubar: bool,
    status_item: bool,
    popup: bool,
    ordered: bool,
    backing_type: i32,
    opaque: bool,
    level: i32,
    resolution: f64,
    tags: [u8; 16],
    layer_context: Option<Object>,
    surfaces: Surfaces<Object>,
    bitmap: Option<Bitmap>,
    flush_sequence: u32,
    /// Hash of the last published frame, kept for windows with surfaces.
    last_digest: Option<u64>,
}

fn registry() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn packet(op: u32, id: u32) -> AquaIpcMsg {
    AquaIpcMsg {
        magic: 0,
        op,
        wid: id,
        pid: 0,
        x: 0,
        y: 0,
        w: 0,
        h: 0,
        arg0: 0,
        seq: 0,
        text: [0; 24],
    }
}

fn geometry_packet(op: u32, id: u32, rect: Rect) -> AquaIpcMsg {
    AquaIpcMsg {
        x: rect.origin.x as i32,
        y: rect.origin.y as i32,
        w: rect.size.width as u32,
        h: rect.size.height as u32,
        ..packet(op, id)
    }
}

pub fn create(backing_type: i32, origin: Point, region: Option<Rect>) -> Option<u32> {
    let region = region.unwrap_or(DEFAULT_BOUNDS);
    let axis = |value: f64, extent: u32| {
        let value = value as i32;
        if value < 0 || value >= extent as i32 {
            120.0
        } else {
            f64::from(value)
        }
    };
    let bounds = Rect {
        origin: Point {
            x: axis(origin.x + region.origin.x, DISPLAY.width),
            y: axis(origin.y + region.origin.y, DISPLAY.height),
        },
        size: Size {
            width: region.size.width.trunc(),
            height: region.size.height.trunc(),
        },
    };
    let id = {
        let mut state = registry();
        if state.windows.len() == WINDOW_LIMIT {
            return None;
        }
        let id = state.next_id;
        state.next_id = state.next_id.wrapping_add(1);
        state.windows.insert(
            id,
            Window {
                bounds,
                menubar: false,
                status_item: false,
                popup: false,
                ordered: false,
                backing_type: if backing_type == 0 { 2 } else { backing_type },
                opaque: true,
                level: 0,
                resolution: 1.0,
                tags: [0; 16],
                layer_context: None,
                surfaces: Surfaces::new(),
                bitmap: None,
                flush_sequence: 0,
                last_digest: None,
            },
        );
        id
    };
    runtime::send(geometry_packet(OP_CREATE, id, bounds));
    tracing::info!(wid = id, ?bounds, "created window");
    Some(id)
}

pub fn order(id: u32, place: i32, relative_to: u32) {
    let surfaces = registry().windows.get_mut(&id).is_some_and(|window| {
        window.ordered = place != 0;
        place != 0 && window.surfaces.has_visible()
    });
    if surfaces {
        reset_observer_backoff();
        crate::appkit::schedule_repaint();
    }
    runtime::send(AquaIpcMsg {
        arg0: place,
        w: relative_to,
        ..packet(OP_ORDER, id)
    });
}

pub fn is_menubar(id: u32) -> bool {
    Registry::get(id, false, |window| window.menubar)
}

pub fn title(id: u32, title: &str) {
    if let Some(window) = registry().windows.get_mut(&id) {
        window.menubar = title == "Menubar";
        window.popup = crate::appkit::tracking_status() || crate::appkit::tracking_title(title);
    }
    // SystemUIServer identifies the extra before its first flush, but only
    // registers it in the following AppKit pre-commit action. Keep the first
    // frame from activating this background process.
    if crate::appkit::tracking_status() || title.starts_with("com.apple.menuextra.") {
        set_level(id, a4d_base::STATUS_LEVEL);
    }
    let mut message = packet(OP_TITLE, id);
    let bytes = title.as_bytes();
    let length = bytes.len().min(message.text.len() - 1);
    message.text[..length].copy_from_slice(&bytes[..length]);
    runtime::send(message);
}

// SystemUIServer owns both extras. Walk its monotonically allocated window
// IDs in creation order so repeated registration never swaps their slots.
fn layout_status<'a>(items: impl Iterator<Item = (u32, &'a mut Rect)>) -> Vec<AquaIpcMsg> {
    let mut right = f64::from(DISPLAY.width);
    let mut moves = Vec::new();
    for (id, bounds) in items {
        right = (right - bounds.size.width).max(0.0);
        if bounds.origin.x != right || bounds.origin.y != 0.0 {
            bounds.origin = Point { x: right, y: 0.0 };
            moves.push(geometry_packet(OP_MOVE, id, *bounds));
        }
    }
    moves
}

fn reflow_status() {
    let moves = layout_status(
        registry()
            .windows
            .iter_mut()
            .filter(|(_, window)| window.status_item)
            .map(|(&id, window)| (id, &mut window.bounds)),
    );
    for message in moves {
        runtime::send(message);
    }
}

pub fn status_item(id: u32, registered: bool) {
    {
        let mut state = registry();
        let Some(window) = state.windows.get_mut(&id) else {
            return;
        };
        window.status_item = registered;
    }
    if registered {
        crate::appkit::install_status_menu();
        set_level(id, a4d_base::STATUS_LEVEL);
    }
    reflow_status();
    order(id, i32::from(registered), 0);
}

pub fn move_to(id: u32, origin: Option<Point>) {
    let mut point = origin.unwrap_or_default();
    if let Some(window) = registry().windows.get_mut(&id) {
        if window.status_item {
            // Ignore AppKit's offscreen parking coordinates.
            point = window.bounds.origin;
        } else if origin.is_some() {
            window.bounds.origin = point;
        }
    }
    runtime::send(AquaIpcMsg {
        x: point.x as i32,
        y: point.y as i32,
        ..packet(OP_MOVE, id)
    });
}

pub fn resize(id: u32, region: Option<Rect>, offset: Point, window_coordinates: bool) {
    let Some(region) = region else { return };
    let (mut shape, status) = {
        let mut state = registry();
        if let Some(window) = state.windows.get_mut(&id) {
            window.bounds.size = region.size;
            if !window.status_item && !window_coordinates {
                window.bounds.origin = Point {
                    x: region.origin.x + offset.x,
                    y: region.origin.y + offset.y,
                };
            }
            (window.bounds, window.status_item)
        } else {
            (region, false)
        }
    };
    if status {
        reflow_status();
        shape = bounds(id);
    }
    runtime::send(geometry_packet(OP_SHAPE, id, shape));
}

pub(crate) fn input_bounds(id: u32, pointer: Point, update: bool) -> Option<Rect> {
    let mut state = registry();
    if update {
        state.pointer = pointer;
        state.pointer_window = id;
    }
    state.windows.get(&id).map(|window| window.bounds)
}

// The compositor knows the stacking order across processes. Only answer
// hits at the last pointer position it delivered to this client.
pub fn pointer_hit(point: Point) -> Option<(u32, Point)> {
    let state = registry();
    let id = state.pointer_window;
    let rect = state.windows.get(&id)?.bounds;
    let local = Point {
        x: point.x - rect.origin.x,
        y: point.y - rect.origin.y,
    };
    (point.x == state.pointer.x
        && point.y == state.pointer.y
        && (0.0..rect.size.width).contains(&local.x)
        && (0.0..rect.size.height).contains(&local.y))
    .then_some((id, local))
}

pub fn pointer() -> Point {
    registry().pointer
}
pub fn bounds(id: u32) -> Rect {
    Registry::get(id, DEFAULT_BOUNDS, |window| window.bounds)
}
pub fn is_ordered(id: u32) -> bool {
    Registry::get(id, false, |window| window.ordered)
}
pub fn backing_type(id: u32) -> i32 {
    Registry::get(id, 2, |window| window.backing_type)
}
pub fn opaque(id: u32) -> bool {
    Registry::get(id, true, |window| window.opaque)
}
pub fn level(id: u32) -> i32 {
    Registry::get(id, 0, |window| window.level)
}
pub fn resolution(id: u32) -> f64 {
    Registry::get(id, 1.0, |window| window.resolution)
}
pub fn tags(id: u32) -> [u8; 16] {
    Registry::get(id, [0; 16], |window| window.tags)
}

impl Registry {
    fn get<T>(id: u32, default: T, field: impl FnOnce(&Window) -> T) -> T {
        registry().windows.get(&id).map_or(default, field)
    }
}

pub fn set_opaque(id: u32, opaque: bool) {
    if let Some(window) = registry().windows.get_mut(&id) {
        window.opaque = opaque;
    }
}

pub fn set_level(id: u32, level: i32) {
    let found = {
        let mut state = registry();
        if let Some(window) = state.windows.get_mut(&id) {
            window.level = level;
            true
        } else {
            false
        }
    };
    if found {
        runtime::send(AquaIpcMsg {
            arg0: level,
            ..packet(OP_LEVEL, id)
        });
    }
}

pub fn set_resolution(id: u32, resolution: f64) {
    if resolution > 0.0
        && let Some(window) = registry().windows.get_mut(&id)
    {
        window.resolution = resolution;
    }
}

pub fn update_tags(id: u32, tags: &[u8], clear: bool) {
    if let Some(window) = registry().windows.get_mut(&id) {
        for (existing, new) in window.tags.iter_mut().zip(tags) {
            if clear {
                *existing &= !new
            } else {
                *existing |= new
            }
        }
    }
}

pub fn set_layer(id: u32, context: Option<Object>) {
    // Release the replaced context, or one for an unknown window, after the
    // registry unlocks. Deallocating a CAContext may call back into SkyLight.
    let unused = {
        let mut state = registry();
        match state.windows.get_mut(&id) {
            Some(window) => std::mem::replace(&mut window.layer_context, context),
            None => context,
        }
    };
    drop(unused);
}

pub fn release(id: u32) {
    let window = registry().windows.remove(&id);
    let status = window.is_some_and(|window| window.status_item);
    runtime::send(packet(OP_RELEASE, id));
    if status {
        reflow_status();
    }
}

pub fn bitmap_context(id: u32) -> Option<cf::Object> {
    let mut state = registry();
    if let Some(window) = state.windows.get_mut(&id) {
        return bitmap(window, id).map(|bitmap| bitmap.context.clone());
    }
    Bitmap::new(DEFAULT_SIZE, None).map(|bitmap| bitmap.context)
}

fn bitmap(window: &mut Window, id: u32) -> Option<&Bitmap> {
    if !window
        .bitmap
        .as_ref()
        .is_some_and(|bitmap| bitmap.matches(window.bounds.size))
    {
        window.bitmap = Some(Bitmap::new(window.bounds.size, Some(id))?);
    }
    window.bitmap.as_ref()
}

/// What a flush did with the window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Flushed {
    /// Nothing was rendered or announced.
    Nothing,
    /// Rendered, but the frame equals the last published one, so nothing was sent.
    Unchanged,
    Published,
}

pub fn flush(id: u32) {
    flush_frame(id, false);
}

/// Render and publish a window. With `suppress_unchanged`, a frame whose hash
/// equals the last published one is not published, so an idle surface window
/// sends nothing. Any published frame of a surface window records its hash.
fn flush_frame(id: u32, suppress_unchanged: bool) -> Flushed {
    if RENDERING.with(|active| active.replace(true)) {
        return Flushed::Nothing;
    }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            RENDERING.with(|active| active.set(false));
        }
    }
    let _reset = Reset;
    let _render = RENDER_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    resolve_surfaces(id);
    let render = {
        let mut state = registry();
        state.windows.get_mut(&id).and_then(|window| {
            let layer = window.layer_context.clone();
            let surfaces: Vec<(Rect, Object)> = window
                .surfaces
                .visible()
                .filter_map(|surface| Some((surface.bounds, surface.context.clone()?)))
                .collect();
            if layer.is_none() && surfaces.is_empty() {
                return None;
            }
            (window.bounds.size.width >= 1.0 && window.bounds.size.height >= 1.0).then_some(())?;
            Some((layer, surfaces, bitmap(window, id)?.clone(), window.popup))
        })
    };
    if let Some((layer, surfaces, bitmap, popup)) = render {
        tracing::debug!(wid = id, surfaces = surfaces.len(), "rendering window");
        bitmap.render(layer.as_ref(), popup, &surfaces);
    }
    let message = {
        let mut state = registry();
        let Some(window) = state.windows.get_mut(&id) else {
            return Flushed::Nothing;
        };
        let Some(bitmap) = &window.bitmap else {
            return Flushed::Nothing;
        };
        let digest = (!window.surfaces.is_empty()).then(|| bitmap.digest());
        if suppress_unchanged && digest.is_some() && digest == window.last_digest {
            return Flushed::Unchanged;
        }
        if !bitmap.publish(id) {
            return Flushed::Nothing;
        }
        if digest.is_some() {
            window.last_digest = digest;
        }
        window.flush_sequence = window.flush_sequence.wrapping_add(1);
        AquaIpcMsg {
            w: bitmap.width as u32,
            h: bitmap.height as u32,
            arg0: bitmap.stride() as i32,
            seq: window.flush_sequence,
            ..geometry_packet(OP_FLUSH, id, window.bounds)
        }
    };
    runtime::send(message);
    Flushed::Published
}

pub fn repaint() {
    for id in matching(|window| window.layer_context.is_some() || window.surfaces.has_visible()) {
        flush(id);
    }
}

fn matching(select: impl Fn(&Window) -> bool) -> Vec<u32> {
    registry()
        .windows
        .iter()
        .filter_map(|(&id, window)| select(window).then_some(id))
        .collect()
}

/// Repaint only windows that have ordered-in bound surfaces, publishing only
/// frames that changed. Returns the windows rendered and the frames published.
pub fn repaint_surfaces() -> (usize, usize) {
    let (mut rendered, mut published) = (0, 0);
    for id in matching(|window| window.surfaces.has_visible()) {
        match flush_frame(id, true) {
            Flushed::Nothing => {}
            Flushed::Unchanged => rendered += 1,
            Flushed::Published => {
                rendered += 1;
                published += 1;
            }
        }
    }
    (rendered, published)
}

pub fn has_surface_windows() -> bool {
    registry()
        .windows
        .values()
        .any(|window| window.surfaces.has_visible())
}

// Dock commits CoreAnimation transactions without flushing its windows, so
// nothing else tells us its layers changed. A run-loop observer, installed the
// first time a surface binds so apps without surfaces never see it, runs when
// the main loop is about to wait. Order 2_100_000 is after CoreAnimation's own
// commit observer (2_000_000), so the commit has happened.
//
// Rendering can itself wake the loop inside Dock (layout, implicit
// transactions), so a pass can never assume it was caused by a real change.
// Two things bound the cost instead of a skip-our-own-pass flag, which would
// drop a real commit that lands in the same iteration: a pass publishes only
// frames whose hash differs from the last published one, and the interval
// between passes backs off from 100 ms to 1 s while passes find nothing new.
// A throttled tick is deferred to the end of the interval, not dropped.
const OBSERVER_ACTIVITY_BEFORE_WAITING: usize = 0x20;
const OBSERVER_ORDER: isize = 2_100_000;

static OBSERVER: Once = Once::new();
static SURFACE_PASS_PENDING: AtomicBool = AtomicBool::new(false);
static OBSERVER_STATE: Mutex<ObserverState> = Mutex::new(ObserverState {
    last_pass: None,
    backoff: Backoff::new(),
    stats: Stats::new(),
});

struct ObserverState {
    last_pass: Option<Instant>,
    backoff: Backoff,
    stats: Stats,
}

fn observer_state() -> MutexGuard<'static, ObserverState> {
    OBSERVER_STATE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

/// Observe at the fast interval again after a surface or window change.
fn reset_observer_backoff() {
    observer_state().backoff.reset();
}

fn install_observer() {
    OBSERVER.call_once(|| {
        let dispatch = tracing::dispatcher::get_default(Clone::clone);
        let installed = darwin::run_loop_observe(
            OBSERVER_ACTIVITY_BEFORE_WAITING,
            OBSERVER_ORDER,
            move || tracing::dispatcher::with_default(&dispatch, observer_tick),
        );
        tracing::info!(installed, "surface run-loop observer");
    });
}

fn observer_tick() {
    if !has_surface_windows() || SURFACE_PASS_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    let delay = {
        let state = observer_state();
        let interval = Duration::from_millis(state.backoff.interval_ms());
        state.last_pass.map_or(Duration::ZERO, |last| {
            interval.saturating_sub(last.elapsed())
        })
    };
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    darwin::main_after(
        move || {
            tracing::dispatcher::with_default(&dispatch, || {
                darwin::autorelease_pool(observer_pass);
                SURFACE_PASS_PENDING.store(false, Ordering::Release);
            })
        },
        delay.as_millis() as u64,
    );
}

fn observer_pass() {
    let (rendered, published) = repaint_surfaces();
    let mut state = observer_state();
    let next = state.backoff.record(published > 0);
    state.last_pass = Some(Instant::now());
    tracing::debug!(
        rendered,
        published,
        next_interval_ms = next,
        "surface observer pass"
    );
    state.stats.record(published);
    let elapsed = u64::try_from(
        OBSERVER_EPOCH
            .get_or_init(Instant::now)
            .elapsed()
            .as_millis(),
    )
    .unwrap_or(u64::MAX);
    if let Some(summary) = state.stats.summary(elapsed) {
        tracing::info!(
            passes = summary.passes,
            published = summary.published,
            skipped = summary.skipped,
            interval_ms = next,
            "surface observer summary"
        );
    }
}

static OBSERVER_EPOCH: OnceLock<Instant> = OnceLock::new();

fn with_surfaces<R>(id: u32, operation: impl FnOnce(&mut Surfaces<Object>) -> R) -> Option<R> {
    registry()
        .windows
        .get_mut(&id)
        .map(|window| operation(&mut window.surfaces))
}

pub fn add_surface(id: u32) -> Option<u32> {
    let surface = with_surfaces(id, Surfaces::add)?;
    tracing::info!(wid = id, sid = surface, "added surface");
    Some(surface)
}

pub fn remove_surface(id: u32, surface: u32) -> bool {
    // The context is released here, after the registry lock is gone.
    let removed = with_surfaces(id, |surfaces| surfaces.remove(surface));
    let ok = matches!(removed, Some(Ok(_)));
    if ok {
        tracing::info!(wid = id, sid = surface, "removed surface");
        reset_observer_backoff();
        crate::appkit::schedule_repaint();
    }
    ok
}

pub fn set_surface_bounds(id: u32, surface: u32, bounds: Rect) -> bool {
    let ok = with_surfaces(id, |surfaces| surfaces.set_bounds(surface, bounds))
        .is_some_and(|r| r.is_ok());
    if ok {
        tracing::debug!(wid = id, sid = surface, ?bounds, "surface bounds");
        reset_observer_backoff();
        crate::appkit::schedule_repaint();
    }
    ok
}

pub fn surface_bounds(id: u32, surface: u32) -> Option<Rect> {
    with_surfaces(id, |surfaces| surfaces.get(surface).map(|s| s.bounds))?.ok()
}

pub fn set_surface_opaque(id: u32, surface: u32, opaque: bool) -> bool {
    with_surfaces(id, |surfaces| surfaces.set_opaque(surface, opaque)).is_some_and(|r| r.is_ok())
}

pub fn surface_opaque(id: u32, surface: u32) -> Option<bool> {
    with_surfaces(id, |surfaces| surfaces.get(surface).map(|s| s.opaque))?.ok()
}

pub fn set_surface_resolution(id: u32, surface: u32, resolution: f64) -> bool {
    with_surfaces(id, |surfaces| surfaces.set_resolution(surface, resolution))
        .is_some_and(|r| r.is_ok())
}

pub fn surface_resolution(id: u32, surface: u32) -> Option<f64> {
    with_surfaces(id, |surfaces| surfaces.get(surface).map(|s| s.resolution))?.ok()
}

pub fn order_surface(id: u32, surface: u32, place: i32, relative: u32) -> bool {
    let ok = with_surfaces(id, |surfaces| surfaces.order(surface, place, relative))
        .is_some_and(|r| r.is_ok());
    if ok {
        tracing::debug!(wid = id, sid = surface, place, relative, "ordered surface");
        reset_observer_backoff();
        crate::appkit::schedule_repaint();
    }
    ok
}

/// `SLSBindSurface` kinds. Kind 4 names a `CAContext`; kind 1 names a window.
pub const BIND_CONTEXT: i32 = 4;

pub fn bind_surface(id: u32, surface: u32, kind: i32, target: u32) -> bool {
    if kind != BIND_CONTEXT {
        tracing::info!(
            wid = id,
            sid = surface,
            kind,
            target,
            "surface bind kind not supported"
        );
        return with_surfaces(id, |surfaces| surfaces.get(surface).is_ok()).unwrap_or(false);
    }
    let context = if target == 0 {
        None
    } else {
        find_context(target)
    };
    let found = context.is_some();
    // Released after the registry lock is gone: deallocating a CAContext can
    // call back into SkyLight.
    let replaced = with_surfaces(id, |surfaces| surfaces.bind(surface, target, context));
    let ok = matches!(replaced, Some(Ok(_)));
    tracing::info!(
        wid = id,
        sid = surface,
        context_id = target,
        found,
        ok,
        "bound surface"
    );
    drop(replaced);
    if ok {
        if target != 0 {
            install_observer();
        }
        reset_observer_backoff();
        crate::appkit::schedule_repaint();
    }
    ok
}

/// Attach contexts that were bound before QuartzCore listed them.
fn resolve_surfaces(id: u32) {
    let Some(pending) = with_surfaces(id, |surfaces| surfaces.unresolved()) else {
        return;
    };
    for (surface, target) in pending {
        if let Some(context) = find_context(target) {
            tracing::info!(
                wid = id,
                sid = surface,
                context_id = target,
                "resolved surface context"
            );
            drop(with_surfaces(id, |surfaces| {
                surfaces.resolve(surface, target, context)
            }));
        }
    }
}

/// Find the live `CAContext` with this `contextId` among `+[CAContext allContexts]`.
#[allow(unsafe_code)]
fn find_context(context_id: u32) -> Option<Object> {
    let class = AnyClass::get(c"CAContext")?;
    objc2::rc::autoreleasepool(|_| {
        // SAFETY: CAContext is QuartzCore's class. `allContexts` returns an
        // NSArray of CAContext, each of which answers `contextId` with a u32.
        unsafe {
            let all: *mut AnyObject = msg_send![class, allContexts];
            if all.is_null() {
                return None;
            }
            let count: usize = msg_send![all, count];
            for index in 0..count {
                let context: *mut AnyObject = msg_send![all, objectAtIndex: index];
                if context.is_null() {
                    continue;
                }
                let found: u32 = msg_send![context, contextId];
                if found == context_id {
                    return Object::retain(context.cast());
                }
            }
            None
        }
    })
}

/// Query the late-loaded CoreGraphics region ABI for a caller-owned region.
///
/// # Safety
/// `region` must be null or a live CoreGraphics region.
#[allow(unsafe_code)]
pub unsafe fn region_bounds(region: Raw) -> Option<Rect> {
    if region.is_null() {
        return None;
    }
    type Bounds = unsafe extern "C" fn(Raw, *mut Rect) -> i32;
    let get_bounds = unsafe { a4d_sys::darwin_fn!(c"CGSGetRegionBounds", Bounds) }?;
    let mut rect = Rect::default();
    let status = unsafe { get_bounds(region, &mut rect) };
    (status == 0 && rect.size.width >= 1.0 && rect.size.height >= 1.0).then_some(rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_slots_follow_widths_and_close_gaps() {
        let mut a = DEFAULT_BOUNDS;
        let mut b = DEFAULT_BOUNDS;
        a.size.width = 38.0;
        b.size.width = 24.0;
        let right = f64::from(DISPLAY.width);
        assert_eq!(
            layout_status([(1, &mut a), (2, &mut b)].into_iter()).len(),
            2
        );
        assert_eq!(a.origin.x, right - 38.0);
        assert_eq!(b.origin.x, right - 62.0);
        assert!(layout_status([(1, &mut a), (2, &mut b)].into_iter()).is_empty());
        a.size.width = 48.0;
        layout_status([(1, &mut a), (2, &mut b)].into_iter());
        assert_eq!(b.origin.x, right - 72.0);
        layout_status([(2, &mut b)].into_iter());
        assert_eq!(b.origin.x, right - 24.0);
    }
}
