//! The process-local SkyLight window registry and corresponding IPC updates.

use crate::bitmap::Bitmap;
use crate::{display::DISPLAY, runtime};
use a4d_base::{
    AquaIpcMsg, OP_CREATE, OP_FLUSH, OP_MOVE, OP_ORDER, OP_RELEASE, OP_SHAPE, OP_TITLE,
};
use a4d_sys::cf;
use a4d_sys::darwin::{Point, Raw, Rect, Size};
use a4d_sys::objc::Object;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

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
    popup: bool,
    ordered: bool,
    backing_type: i32,
    opaque: bool,
    level: i32,
    resolution: f64,
    tags: [u8; 16],
    layer_context: Option<Object>,
    bitmap: Option<Bitmap>,
    flush_sequence: u32,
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
                popup: false,
                ordered: false,
                backing_type: if backing_type == 0 { 2 } else { backing_type },
                opaque: true,
                level: 0,
                resolution: 1.0,
                tags: [0; 16],
                layer_context: None,
                bitmap: None,
                flush_sequence: 0,
            },
        );
        id
    };
    runtime::send(geometry_packet(OP_CREATE, id, bounds));
    tracing::info!(wid = id, ?bounds, "created window");
    Some(id)
}

pub fn order(id: u32, place: i32, relative_to: u32) {
    if let Some(window) = registry().windows.get_mut(&id) {
        window.ordered = place != 0;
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
        window.popup = crate::appkit::tracking_title(title);
    }
    let mut message = packet(OP_TITLE, id);
    let bytes = title.as_bytes();
    let length = bytes.len().min(message.text.len() - 1);
    message.text[..length].copy_from_slice(&bytes[..length]);
    runtime::send(message);
}

pub fn move_to(id: u32, origin: Option<Point>) {
    if let Some(origin) = origin
        && let Some(window) = registry().windows.get_mut(&id)
    {
        window.bounds.origin = origin;
    }
    let origin = origin.unwrap_or_default();
    runtime::send(AquaIpcMsg {
        x: origin.x as i32,
        y: origin.y as i32,
        ..packet(OP_MOVE, id)
    });
}

pub fn resize(id: u32, region: Option<Rect>, offset: Point, window_coordinates: bool) {
    let Some(region) = region else { return };
    let bounds = {
        let mut state = registry();
        if let Some(window) = state.windows.get_mut(&id) {
            window.bounds.size = region.size;
            if !window_coordinates {
                window.bounds.origin = Point {
                    x: region.origin.x + offset.x,
                    y: region.origin.y + offset.y,
                };
            }
            window.bounds
        } else {
            region
        }
    };
    runtime::send(geometry_packet(OP_SHAPE, id, bounds));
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
    if let Some(window) = registry().windows.get_mut(&id) {
        window.level = level;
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
    drop(window);
    runtime::send(packet(OP_RELEASE, id));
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

pub fn flush(id: u32) {
    if RENDERING.with(|active| active.replace(true)) {
        return;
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
    let render = {
        let mut state = registry();
        state.windows.get_mut(&id).and_then(|window| {
            let layer = window.layer_context.clone()?;
            (window.bounds.size.width >= 1.0 && window.bounds.size.height >= 1.0).then_some(())?;
            Some((layer, bitmap(window, id)?.clone(), window.popup))
        })
    };
    if let Some((layer, bitmap, popup)) = render {
        bitmap.render(&layer, popup);
    }
    let message = {
        let mut state = registry();
        let Some(window) = state.windows.get_mut(&id) else {
            return;
        };
        let Some(bitmap) = &window.bitmap else { return };
        if !bitmap.publish(id) {
            return;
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
}

pub fn repaint() {
    let ids: Vec<_> = registry()
        .windows
        .iter()
        .filter_map(|(&id, window)| window.layer_context.is_some().then_some(id))
        .collect();
    for id in ids {
        flush(id);
    }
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
