//! Local rendering resources and IPC updates for WindowServer windows.

use crate::bitmap::Bitmap;
use crate::runtime;
use crate::surface::{Backoff, Stats, Surfaces};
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
use sugarplum_models::{
    BackingType, ConnectionId, ContextId, DesktopPoint, DesktopRect, DesktopSize, OrderPlace,
    SurfaceId, SurfacePlace, WindowId, WindowLevel, WindowTags,
};
use sugarplum_protocol::{ClientMessage, Geometry, Hit, Metadata};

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
});
static RENDER_LOCK: Mutex<()> = Mutex::new(());

thread_local! {
    static RENDERING: Cell<bool> = const { Cell::new(false) };
}

struct Registry {
    windows: BTreeMap<WindowId, Window>,
}

struct Window {
    bounds: Rect,
    menubar: bool,
    status_item: bool,
    popup: bool,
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

fn wire_rect(rect: Rect) -> DesktopRect {
    DesktopRect::new(
        rect.origin.x as i32,
        rect.origin.y as i32,
        rect.size.width as u32,
        rect.size.height as u32,
    )
}

pub fn create(backing_type: BackingType, origin: Point, region: Option<Rect>) -> Option<WindowId> {
    let region = region.unwrap_or(DEFAULT_BOUNDS);
    let bounds = Rect {
        origin: Point {
            x: origin.x + region.origin.x,
            y: origin.y + region.origin.y,
        },
        size: region.size,
    };
    let geometry: Geometry = runtime::request(ClientMessage::Create {
        wid: WindowId::NONE,
        rect: wire_rect(bounds),
        backing_type,
    })?;
    let id = geometry.wid;
    let bounds = desktop_rect(geometry.rect);
    registry().windows.insert(
        id,
        Window {
            bounds,
            menubar: false,
            status_item: false,
            popup: false,
            layer_context: None,
            surfaces: Surfaces::new(),
            bitmap: None,
            flush_sequence: 0,
            last_digest: None,
        },
    );
    tracing::info!(wid = id.0, ?bounds, "created window");
    Some(id)
}

pub fn order(id: WindowId, place: OrderPlace, relative_to: WindowId) {
    runtime::send(ClientMessage::Order {
        wid: id,
        place,
        relative_to,
    });
    if place != OrderPlace::Out {
        schedule_ordered_surfaces(id);
    }
}

fn schedule_ordered_surfaces(id: WindowId) {
    if Registry::get(id, false, |window| window.surfaces.has_visible()) {
        reset_observer_backoff();
        crate::appkit::schedule_repaint();
    }
}

pub fn is_menubar(id: WindowId) -> bool {
    Registry::get(id, false, |window| window.menubar)
}

pub fn title(id: WindowId, title: &str) {
    let status_popup = crate::appkit::tracking_status();
    if let Some(window) = registry().windows.get_mut(&id) {
        window.menubar = title == "Menubar";
        window.popup = status_popup || crate::appkit::tracking_title(title);
    }
    runtime::send(ClientMessage::Title {
        wid: id,
        title: title.to_owned(),
        status_popup,
    });
}

pub(crate) fn status_frame(geometry: Geometry) {
    let Geometry { wid, rect } = geometry;
    let origin = Point {
        x: f64::from(rect.origin.x),
        y: f64::from(rect.origin.y),
    };
    {
        let mut state = registry();
        let Some(window) = state.windows.get_mut(&wid) else {
            return;
        };
        if !window.status_item {
            return;
        }
        window.bounds.origin = origin;
    }
    // AppKit may call back into our geometry APIs. Never hold the registry here.
    runtime::on_main(
        move || {
            let current = registry()
                .windows
                .get(&wid)
                .is_some_and(|w| w.status_item && w.bounds.origin == origin);
            if current {
                crate::appkit::place_status(
                    wid,
                    Point {
                        x: origin.x,
                        y: f64::from(runtime::display_config().height)
                            - origin.y
                            - f64::from(rect.size.height),
                    },
                );
            }
        },
        true,
    );
}

pub fn status_item(id: WindowId, registered: bool) {
    {
        let mut state = registry();
        let Some(window) = state.windows.get_mut(&id) else {
            return;
        };
        window.status_item = registered;
    }
    if registered {
        crate::appkit::install_status_menu();
    }
    runtime::send(ClientMessage::StatusItem {
        wid: id,
        registered,
    });
    if registered {
        schedule_ordered_surfaces(id);
    }
}

pub fn move_to(id: WindowId, origin: Option<Point>) {
    let point = origin.unwrap_or_default();
    // The reader thread applies the accepted geometry.
    runtime::request::<Geometry>(ClientMessage::Move {
        wid: id,
        origin: DesktopPoint::new(point.x as i32, point.y as i32),
    });
}

pub fn resize(id: WindowId, region: Option<Rect>, offset: Point, window_coordinates: bool) {
    let Some(region) = region else { return };
    let shape = Rect {
        origin: Point {
            x: region.origin.x + offset.x,
            y: region.origin.y + offset.y,
        },
        size: region.size,
    };
    runtime::request::<Geometry>(ClientMessage::Shape {
        wid: id,
        rect: wire_rect(shape),
        keep_origin: window_coordinates,
    });
}

pub(crate) fn apply_geometry(geometry: Geometry) {
    if let Some(window) = registry().windows.get_mut(&geometry.wid) {
        window.bounds = desktop_rect(geometry.rect);
    }
}

pub(crate) fn input_bounds(id: WindowId) -> Option<Rect> {
    registry().windows.get(&id).map(|window| window.bounds)
}

pub fn hit(point: Point) -> Option<(WindowId, ConnectionId, Point)> {
    if !point.x.is_finite() || !point.y.is_finite() {
        return None;
    }
    let hit: Hit = runtime::request(ClientMessage::WindowAt {
        point: DesktopPoint::new(point.x.floor() as i32, point.y.floor() as i32),
    })?;
    let local = Point {
        x: point.x - f64::from(hit.origin.x),
        y: point.y - f64::from(hit.origin.y),
    };
    Some((hit.wid, hit.owner, local))
}

pub fn bounds(id: WindowId) -> Option<Rect> {
    runtime::request(ClientMessage::WindowBounds { wid: id })
        .map(|geometry: Geometry| desktop_rect(geometry.rect))
}

fn desktop_rect(rect: DesktopRect) -> Rect {
    Rect {
        origin: Point {
            x: rect.origin.x.into(),
            y: rect.origin.y.into(),
        },
        size: Size {
            width: rect.size.width.into(),
            height: rect.size.height.into(),
        },
    }
}

pub(crate) fn cached_bounds(id: WindowId) -> Rect {
    Registry::get(id, DEFAULT_BOUNDS, |window| window.bounds)
}
pub fn is_ordered(id: WindowId) -> bool {
    metadata(id).is_some_and(|window| window.ordered)
}
pub fn backing_type(id: WindowId) -> BackingType {
    metadata(id).map_or(BackingType::BUFFERED, |window| window.backing_type)
}
pub fn opaque(id: WindowId) -> bool {
    metadata(id).is_none_or(|window| window.opaque)
}
pub fn level(id: WindowId) -> WindowLevel {
    metadata(id).map_or_else(WindowLevel::default, |window| window.level)
}
pub fn resolution(id: WindowId) -> f64 {
    metadata(id).map_or(1.0, |window| window.resolution)
}
pub fn tags(id: WindowId) -> WindowTags {
    metadata(id).map_or_else(WindowTags::default, |window| window.tags)
}

fn metadata(id: WindowId) -> Option<Metadata> {
    runtime::request(ClientMessage::WindowMetadata { wid: id })
}

impl Registry {
    fn get<T>(id: WindowId, default: T, field: impl FnOnce(&Window) -> T) -> T {
        registry().windows.get(&id).map_or(default, field)
    }
}

pub fn set_opaque(id: WindowId, opaque: bool) {
    runtime::send(ClientMessage::WindowOpacity { wid: id, opaque });
}

pub fn set_level(id: WindowId, level: WindowLevel) {
    runtime::send(ClientMessage::Level { wid: id, level });
}

pub fn set_resolution(id: WindowId, resolution: f64) {
    runtime::send(ClientMessage::WindowResolution {
        wid: id,
        resolution,
    });
}

pub fn update_tags(id: WindowId, tags: &[u8], clear: bool) {
    runtime::send(ClientMessage::WindowTags {
        wid: id,
        mask: WindowTags::from_prefix(tags),
        clear,
    });
}

pub fn set_layer(id: WindowId, context: Option<Object>) {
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

pub fn release(id: WindowId) {
    let removed = registry().windows.remove(&id);
    drop(removed);
    runtime::send(ClientMessage::Release { wid: id });
}

pub fn bitmap_context(id: WindowId) -> Option<cf::Object> {
    let mut state = registry();
    if let Some(window) = state.windows.get_mut(&id) {
        return bitmap(window, id).map(|bitmap| bitmap.context.clone());
    }
    Bitmap::new(DEFAULT_SIZE, None).map(|bitmap| bitmap.context)
}

fn bitmap(window: &mut Window, id: WindowId) -> Option<&Bitmap> {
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

pub fn flush(id: WindowId) {
    flush_frame(id, false);
}

/// Render and publish a window. With `suppress_unchanged`, a frame whose hash
/// equals the last published one is not published, so an idle surface window
/// sends nothing. Any published frame of a surface window records its hash.
fn flush_frame(id: WindowId, suppress_unchanged: bool) -> Flushed {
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
        tracing::debug!(wid = id.0, surfaces = surfaces.len(), "rendering window");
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
        ClientMessage::Flush {
            wid: id,
            size: DesktopSize::new(bitmap.width as u32, bitmap.height as u32),
            stride: bitmap.stride() as u32,
            frame: window.flush_sequence,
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

fn matching(select: impl Fn(&Window) -> bool) -> Vec<WindowId> {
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

fn with_surfaces<R>(id: WindowId, operation: impl FnOnce(&mut Surfaces<Object>) -> R) -> Option<R> {
    registry()
        .windows
        .get_mut(&id)
        .map(|window| operation(&mut window.surfaces))
}

pub fn add_surface(id: WindowId) -> Option<SurfaceId> {
    let surface = with_surfaces(id, Surfaces::add)?;
    tracing::info!(wid = id.0, sid = surface.0, "added surface");
    Some(surface)
}

pub fn remove_surface(id: WindowId, surface: SurfaceId) -> bool {
    // The context is released here, after the registry lock is gone.
    let removed = with_surfaces(id, |surfaces| surfaces.remove(surface));
    let ok = matches!(removed, Some(Ok(_)));
    if ok {
        tracing::info!(wid = id.0, sid = surface.0, "removed surface");
        reset_observer_backoff();
        crate::appkit::schedule_repaint();
    }
    ok
}

pub fn set_surface_bounds(id: WindowId, surface: SurfaceId, bounds: Rect) -> bool {
    let ok = with_surfaces(id, |surfaces| surfaces.set_bounds(surface, bounds))
        .is_some_and(|r| r.is_ok());
    if ok {
        tracing::debug!(wid = id.0, sid = surface.0, ?bounds, "surface bounds");
        reset_observer_backoff();
        crate::appkit::schedule_repaint();
    }
    ok
}

pub fn surface_bounds(id: WindowId, surface: SurfaceId) -> Option<Rect> {
    with_surfaces(id, |surfaces| surfaces.get(surface).map(|s| s.bounds))?.ok()
}

pub fn set_surface_opaque(id: WindowId, surface: SurfaceId, opaque: bool) -> bool {
    with_surfaces(id, |surfaces| surfaces.set_opaque(surface, opaque)).is_some_and(|r| r.is_ok())
}

pub fn surface_opaque(id: WindowId, surface: SurfaceId) -> Option<bool> {
    with_surfaces(id, |surfaces| surfaces.get(surface).map(|s| s.opaque))?.ok()
}

pub fn set_surface_resolution(id: WindowId, surface: SurfaceId, resolution: f64) -> bool {
    with_surfaces(id, |surfaces| surfaces.set_resolution(surface, resolution))
        .is_some_and(|r| r.is_ok())
}

pub fn surface_resolution(id: WindowId, surface: SurfaceId) -> Option<f64> {
    with_surfaces(id, |surfaces| surfaces.get(surface).map(|s| s.resolution))?.ok()
}

pub fn order_surface(
    id: WindowId,
    surface: SurfaceId,
    place: SurfacePlace,
    relative: SurfaceId,
) -> bool {
    let ok = with_surfaces(id, |surfaces| surfaces.order(surface, place, relative))
        .is_some_and(|r| r.is_ok());
    if ok {
        tracing::debug!(
            wid = id.0,
            sid = surface.0,
            place = i32::from(place),
            relative = relative.0,
            "ordered surface"
        );
        reset_observer_backoff();
        crate::appkit::schedule_repaint();
    }
    ok
}

/// `SLSBindSurface` kinds. Kind 4 names a `CAContext`; kind 1 names a window.
pub const BIND_CONTEXT: i32 = 4;

pub fn bind_surface(id: WindowId, surface: SurfaceId, kind: i32, target: u32) -> bool {
    if kind != BIND_CONTEXT {
        tracing::info!(
            wid = id.0,
            sid = surface.0,
            kind,
            target,
            "surface bind kind not supported"
        );
        return with_surfaces(id, |surfaces| surfaces.get(surface).is_ok()).unwrap_or(false);
    }
    let context_id = ContextId(target);
    let context = if target == 0 {
        None
    } else {
        find_context(context_id)
    };
    let found = context.is_some();
    // Released after the registry lock is gone: deallocating a CAContext can
    // call back into SkyLight.
    let replaced = with_surfaces(id, |surfaces| surfaces.bind(surface, context_id, context));
    let ok = matches!(replaced, Some(Ok(_)));
    tracing::info!(
        wid = id.0,
        sid = surface.0,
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
fn resolve_surfaces(id: WindowId) {
    let Some(pending) = with_surfaces(id, |surfaces| surfaces.unresolved()) else {
        return;
    };
    for (surface, target) in pending {
        if let Some(context) = find_context(target) {
            tracing::info!(
                wid = id.0,
                sid = surface.0,
                context_id = target.0,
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
fn find_context(context_id: ContextId) -> Option<Object> {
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
                if found == context_id.0 {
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
