//! Local rendering resources and IPC updates for WindowServer windows.

use crate::surface::{Backoff, Error, Stats, Surfaces};
use crate::{SkyLight, lock, runtime};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use sugarplum_layer_readback::bitmap::{Bitmap, Detail};
use sugarplum_models::{
    BackingType, ConnectionId, ContextId, DesktopPoint, DesktopRect, DesktopSize, MenuBarRecord,
    OrderPlace, PixelScale, SurfaceId, SurfacePlace, WindowId, WindowLevel, WindowTags,
};
use sugarplum_protocol::transaction::{self, Operation};
use sugarplum_protocol::{ClientMessage, FadeProperty, Geometry, Hit, Metadata};
use sugarplum_sys::cf;
use sugarplum_sys::darwin::{self, Point, Rect, RunLoopModes, Size};
use sugarplum_sys::quartzcore::CaContext;

/// The size of a window created without a region.
pub const DEFAULT_SIZE: DesktopSize = DesktopSize::new(240, 320);
/// [`DEFAULT_SIZE`] at the origin.
pub const DEFAULT_BOUNDS: DesktopRect = DesktopRect::new(0, 0, 240, 320);

thread_local! {
    static RENDERING: Cell<bool> = const { Cell::new(false) };
    /// When the large windows were last published during menu tracking.
    static LARGE_PUBLISHED: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// How long after a menu closes the windows are read again for what its command changed.
const SETTLING_REPAINTS: [Duration; 4] = [
    Duration::from_millis(250),
    Duration::from_millis(600),
    Duration::from_millis(1000),
    Duration::from_millis(1500),
];

/// How often the large windows are published while a menu is open.
const LARGE_PUBLISH_INTERVAL: Duration = Duration::from_millis(250);

/// What SkyLight knows about its app's windows.
#[derive(Default)]
pub(crate) struct Registry {
    windows: BTreeMap<WindowId, Window>,
    /// The window the app last named as its menu bar image in `SLSSetMenuBars`, and its inactive
    /// one: the app's own information, kept to know which of its windows hold the bar.
    menu_bar_windows: [WindowId; 2],
}

/// Which of a window's cached WindowServer replies a query reads.
type Slot<T> = fn(&mut Window) -> &mut Option<T>;

impl Registry {
    /// Forget what WindowServer said about a window, for every message that can change what it
    /// would answer. This is the one place that decides, so a new message must be listed here: no
    /// variant is matched by a wildcard. The socket is ordered, so a request made after the message
    /// sees its effect. A reply that was already in flight is dropped by the epoch, see
    /// [`cached_reply`].
    pub(crate) fn invalidate(&mut self, message: &ClientMessage) {
        use ClientMessage as C;
        let wid = match *message {
            // Geometry: bounds, and for a status item whatever origin the server keeps.
            C::Create { wid, .. } | C::Shape { wid, .. } | C::Move { wid, .. } => wid,
            // Metadata: `ordered`, the level, tags, opacity, resolution. The title can make the
            // server give a menu extra the status level. A status registration sets that level.
            C::Order { wid, .. }
            | C::Title { wid, .. }
            | C::Level { wid, .. }
            | C::StatusItem { wid, .. }
            | C::WindowOpacity { wid, .. }
            | C::WindowResolution { wid, .. }
            | C::WindowTags { wid, .. } => wid,
            // The window is gone, and with it its entry; nothing answers for it any more.
            C::Release { wid } => wid,
            // Neither a window's geometry nor its metadata carries a frame's pixels, the fade
            // properties, or anything else these set.
            C::Flush { .. }
            | C::WindowFade { .. }
            | C::WindowBounds { .. }
            | C::WindowMetadata { .. }
            | C::Connect
            | C::AppPolicy(_)
            | C::ActivatePid { .. }
            | C::DeferredOrdering { .. }
            // A transaction invalidates per operation when it is committed, see
            // `transaction_commit`; the group messages change no reply cached here.
            | C::Transaction { .. }
            | C::AddToOrderingGroup { .. }
            | C::RemoveFromOrderingGroup { .. }
            | C::CopyOrderingGroup { .. }
            | C::WindowAt { .. }
            | C::Spaces { .. }
            | C::PointerState
            | C::DockBounds
            | C::BackgroundEvents { .. }
            | C::BackgroundMask { .. }
            | C::MenuBars(_)
            | C::Screenshot { .. }
            | C::MachRequest { .. }
            | C::MachMemoryData { .. }
            | C::Present
            | C::WindowList { .. } => return,
        };
        self.forget_replies(wid);
    }

    /// Forget what WindowServer said about every window.
    pub(crate) fn forget_all_replies(&mut self) {
        for window in self.windows.values_mut() {
            window.geometry = None;
            window.metadata = None;
            window.cache_epoch = window.cache_epoch.wrapping_add(1);
        }
    }

    /// Forget the replies a transaction operation can change, as the single request it stands for
    /// would.
    pub(crate) fn invalidate_for(&mut self, operation: &Operation) {
        let wid = operation.wid();
        self.forget_replies(wid);
    }

    fn forget_replies(&mut self, wid: WindowId) {
        if let Some(window) = self.windows.get_mut(&wid) {
            window.geometry = None;
            window.metadata = None;
            window.cache_epoch = window.cache_epoch.wrapping_add(1);
        }
    }
}

/// The reply WindowServer gave to a query about one of this process's windows, from the cache if
/// there is one, else from `fetch`, which makes the round trip. Windows the process does not own are
/// never cached. A reply is kept only if nothing that could change it was sent while it was in
/// flight, which the window's epoch tells.
fn cached_reply<T: Copy>(
    registry: &Mutex<Registry>,
    id: WindowId,
    slot: Slot<T>,
    fetch: impl FnOnce() -> Option<T>,
) -> Option<T> {
    let epoch = {
        let mut state = lock(registry);
        let window = state.windows.get_mut(&id);
        match window {
            None => None,
            Some(window) => {
                if let Some(reply) = *slot(window) {
                    return Some(reply);
                }
                Some(window.cache_epoch)
            }
        }
    };
    let reply = fetch()?;
    if let Some(epoch) = epoch
        && let Some(window) = lock(registry).windows.get_mut(&id)
        && window.cache_epoch == epoch
    {
        *slot(window) = Some(reply);
    }
    Some(reply)
}

struct Window {
    bounds: DesktopRect,
    /// The last [`Geometry`] and [`Metadata`] WindowServer answered for this window, dropped when
    /// a message that can change them is sent or WindowServer moves the window (see
    /// [`Registry::invalidate`]).
    geometry: Option<Geometry>,
    metadata: Option<Metadata>,
    /// Counts the times the cache was dropped.
    cache_epoch: u64,
    scale: PixelScale,
    generation: u32,
    status_item: bool,
    /// At the pop-up menu level, which AppKit sets on every menu window, including the ones
    /// HIToolbox opens by itself when the pointer moves to another title.
    popup_level: bool,
    /// Whether the app has ordered it in (SLSOrderWindow and the transaction order both set it).
    ordered: bool,
    layer_context: Option<CaContext>,
    surfaces: Surfaces<CaContext>,
    bitmap: Option<Bitmap>,
    flush_sequence: u32,
    /// Whether the published frame was drawn without shadows.
    degraded: bool,
}

const fn wire_rect(rect: Rect) -> DesktopRect {
    DesktopRect::new(
        rect.origin.x as i32,
        rect.origin.y as i32,
        rect.size.width as u32,
        rect.size.height as u32,
    )
}

/// A desktop rectangle as the CoreGraphics rectangle of the Apple ABI.
fn cg_rect(rect: DesktopRect) -> Rect {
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

fn bitmap(window: &mut Window, id: WindowId) -> Option<&Bitmap> {
    let scale = window.scale;
    if !window
        .bitmap
        .as_ref()
        .is_some_and(|bitmap| bitmap.matches(window.bounds.size, scale))
    {
        window.bitmap = Some(Bitmap::new(window.bounds.size, scale, Some(id))?);
        window.generation = window.generation.wrapping_add(1);
    }
    window.bitmap.as_ref()
}

/// Whether a shape keeps the window where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeCoordinates {
    /// The region and offset place the window on screen.
    Screen,
    /// The region is relative to the window, which keeps its origin.
    Window,
}

/// What an update does with the window tag bits it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagChange {
    /// Set the named bits.
    Set,
    /// Clear the named bits.
    Clear,
}

/// Which rendered frames a flush sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Publish {
    /// Every frame.
    Always,
    /// Only a frame that differs from the published one, drawn without shadows.
    IfChanged,
    /// Only a frame that differs from the published one, drawn in full.
    IfChangedFull,
}

/// What a `SLSBindSurface` call asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// Draw the `CAContext` with this ID, or unbind with ID 0.
    Context(ContextId),
    /// A bind kind that isn't supported, such as naming a window.
    Unsupported {
        /// Apple's bind kind.
        kind: i32,
        /// The object it names.
        target: u32,
    },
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

// Dock commits CoreAnimation transactions without flushing its windows, so
// nothing else tells us its layers changed. A run-loop observer, installed the
// first time a surface binds so apps without surfaces never see it, runs when
// the main loop is about to wait. Order 2_100_000 is after CoreAnimation's own
// commit observer (2_000_000), so the commit has happened.
//
// Passes are paced from the start of the previous one. Input resets the
// backoff, and the next tick then replaces a pass already scheduled further out.
//
// Rendering can itself wake the loop inside Dock (layout, implicit
// transactions), so a pass can never assume it was caused by a real change.
// Two things bound the cost instead of a skip-our-own-pass flag, which would
// drop a real commit that lands in the same iteration: a pass publishes only
// frames whose hash differs from the last published one, and the interval
// between passes backs off from 16 ms to 1 s while passes find nothing new.
// A throttled tick is deferred to the end of the interval, not dropped.
const OBSERVER_ORDER: isize = 2_100_000;
/// The least time the main queue gets between passes, however long they take.
const PASS_GAP: Duration = Duration::from_millis(4);

/// The run-loop observer that repaints surface windows.
#[derive(Default)]
pub(crate) struct Observer {
    installed: OnceLock<()>,
    state: Mutex<ObserverState>,
}

#[derive(Default)]
struct ObserverState {
    /// When the last pass started.
    last_pass: Option<Instant>,
    /// When the scheduled pass is due.
    pending: Option<Instant>,
    /// The first pass, which the summaries count from.
    epoch: Option<Instant>,
    backoff: Backoff,
    stats: Stats,
}

impl SkyLight {
    /// Ask WindowServer for a window covering `region` offset by `origin`.
    /// `None` if the request fails.
    pub fn create_window(
        &'static self,
        backing_type: BackingType,
        origin: Point,
        region: Option<Rect>,
    ) -> Option<WindowId> {
        let region = region.unwrap_or_else(|| cg_rect(DEFAULT_BOUNDS));
        let bounds = Rect {
            origin: Point {
                x: origin.x + region.origin.x,
                y: origin.y + region.origin.y,
            },
            size: region.size,
        };
        let geometry: Geometry = self.request(ClientMessage::Create {
            wid: WindowId::NONE,
            rect: wire_rect(bounds),
            backing_type,
        })?;
        let id = geometry.wid;
        let scale = self.display_config().window_scale(PixelScale::new(1.0));
        let bounds = geometry.rect;
        lock(&self.windows).windows.insert(
            id,
            Window {
                bounds,
                geometry: None,
                metadata: None,
                cache_epoch: 0,
                scale,
                generation: 0,
                status_item: false,
                popup_level: false,
                ordered: false,
                layer_context: None,
                surfaces: Surfaces::new(),
                bitmap: None,
                flush_sequence: 0,
                degraded: false,
            },
        );
        tracing::info!(wid = id.0, ?bounds, "created window");
        Some(id)
    }

    /// Restack a window relative to another, or order it out. Every order the app makes comes here:
    /// `SLSOrderWindow`, the window lists and `SLSTransactionOrderWindow`.
    pub fn order_window(&'static self, id: WindowId, place: OrderPlace, relative_to: WindowId) {
        self.send(ClientMessage::Order {
            wid: id,
            place,
            relative_to,
        });
        self.order_locally(id, place);
    }

    /// What ordering a window changes in this process, without telling WindowServer.
    fn order_locally(&'static self, id: WindowId, place: OrderPlace) {
        let ended_menu = self.ends_menu(id, place);
        if let Some(window) = lock(&self.windows).windows.get_mut(&id) {
            window.ordered = place != OrderPlace::Out;
        }
        if place != OrderPlace::Out {
            if self.window_field(id, false, |window| window.popup_level) {
                // A menu opening, or switching to another, cancels the passes a close scheduled.
                self.settle_epoch.fetch_add(1, Ordering::AcqRel);
            }
            self.schedule_ordered_surfaces(id);
        } else if ended_menu && !self.menu_tracking() {
            self.schedule_settling_repaints();
        }
    }

    /// Whether ordering `id` as `place` closes a menu: it is an ordered-in pop-up level window or a
    /// status pop-up and `place` is out.
    fn ends_menu(&self, id: WindowId, place: OrderPlace) -> bool {
        place == OrderPlace::Out
            && self.window_field(id, false, |window| window.ordered && (window.popup_level))
    }

    /// A menu just closed, and the command it chose runs a moment later with no input to follow.
    /// Nothing else tells SkyLight that such a window changed (AppKit does not flush the layer-hosted
    /// ones), so read the windows again a few times over the next second, publishing only what
    /// changed. A change made right after a menu closes is therefore published at most 1.5 s later.
    ///
    /// Each close starts a new epoch, and a pass runs only in the epoch that scheduled it, so a burst
    /// of menus opening and closing leaves one set of passes pending, not one per close. HIToolbox
    /// switches menus with one order-out and one order-in: the out looks like a close, and the in
    /// that follows (a new epoch) cancels its passes.
    fn schedule_settling_repaints(&'static self) {
        let epoch = self.settle_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        for delay in SETTLING_REPAINTS {
            let dispatch = tracing::dispatcher::get_default(Clone::clone);
            darwin::main_after(
                move || {
                    tracing::dispatcher::with_default(&dispatch, || {
                        darwin::autorelease_pool(|| {
                            if self.settling_current(epoch) && !self.menu_tracking() {
                                self.repaint_changed_windows();
                            }
                        });
                    })
                },
                delay,
            );
        }
    }

    /// Whether no menu has opened or closed since `epoch` began.
    fn settling_current(&self, epoch: u64) -> bool {
        self.settle_epoch.load(Ordering::Acquire) == epoch
    }

    /// Flush every window that has something to render, publishing only the frames that changed.
    pub fn repaint_changed_windows(&'static self) {
        for id in self.windows_matching(|_, window| {
            window.layer_context.is_some() || window.surfaces.has_visible()
        }) {
            self.flush_frame(id, Publish::IfChangedFull);
        }
    }

    /// Order a window in front without a relative window, as `SLSOrderFrontConditionally` does.
    /// AppKit uses it on a click to raise a window that is already visible, so the order is always
    /// sent: WindowServer owns the stacking. It is the same order `SLSOrderWindow(cid, id, 1, 0)`
    /// makes.
    pub fn order_front_conditionally(&'static self, id: WindowId) {
        self.order_window(id, OrderPlace::Above, WindowId::NONE);
    }

    /// Whether a menu is open in this process: it has an ordered-in window at the pop-up menu level,
    /// an app's menu or a status item's. Menu tracking redraws on every pointer move, whether or not
    /// a button is down.
    pub(crate) fn menu_tracking(&self) -> bool {
        lock(&self.windows)
            .windows
            .values()
            .any(|window| window.ordered && (window.popup_level))
    }

    fn schedule_ordered_surfaces(&'static self, id: WindowId) {
        if self.window_field(id, false, |window| window.surfaces.has_visible()) {
            self.reset_observer_backoff();
            self.schedule_repaint();
        }
    }

    fn window_field<T>(&self, id: WindowId, default: T, field: impl FnOnce(&Window) -> T) -> T {
        lock(&self.windows).windows.get(&id).map_or(default, field)
    }

    /// Name a window.
    pub fn set_window_title(&'static self, id: WindowId, title: &str) {
        self.send(ClientMessage::Title {
            wid: id,
            title: title.to_owned(),
        });
    }

    pub(crate) fn window_status_frame(&'static self, geometry: Geometry) {
        let Geometry { wid, rect } = geometry;
        let origin = rect.origin;
        {
            let mut state = lock(&self.windows);
            // WindowServer moved the window itself: what it answered before is out of date.
            state.forget_replies(wid);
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
                let current = lock(&self.windows)
                    .windows
                    .get(&wid)
                    .is_some_and(|w| w.status_item && w.bounds.origin == origin);
                if current {
                    crate::appkit::place_status(
                        wid,
                        Point {
                            x: f64::from(origin.x),
                            y: f64::from(self.display_config().size.height)
                                - f64::from(origin.y)
                                - f64::from(rect.size.height),
                        },
                    );
                }
            },
            RunLoopModes::Common,
        );
    }

    /// Register or unregister a window as a menu bar status item.
    pub fn set_status_item(&'static self, id: WindowId, registered: bool) {
        {
            let mut state = lock(&self.windows);
            let Some(window) = state.windows.get_mut(&id) else {
                return;
            };
            window.status_item = registered;
        }
        self.send(ClientMessage::StatusItem {
            wid: id,
            registered,
        });
        if registered {
            self.schedule_ordered_surfaces(id);
        }
    }

    /// Move a window's top-left corner, to the origin if `origin` is `None`.
    pub fn move_window(&'static self, id: WindowId, origin: Option<Point>) {
        let point = origin.unwrap_or_default();
        // The reader thread applies the accepted geometry.
        self.request::<Geometry>(ClientMessage::Move {
            wid: id,
            origin: DesktopPoint::new(point.x as i32, point.y as i32),
        });
    }

    /// Resize and place a window to `region` offset by `offset`. Without a region
    /// nothing changes.
    pub fn shape_window(
        &'static self,
        id: WindowId,
        region: Option<Rect>,
        offset: Point,
        coordinates: ShapeCoordinates,
    ) {
        let Some(region) = region else { return };
        let shape = Rect {
            origin: Point {
                x: region.origin.x + offset.x,
                y: region.origin.y + offset.y,
            },
            size: region.size,
        };
        self.request::<Geometry>(ClientMessage::Shape {
            wid: id,
            rect: wire_rect(shape),
            keep_origin: coordinates == ShapeCoordinates::Window,
        });
    }

    pub(crate) fn apply_geometry(&self, geometry: Geometry) {
        if let Some(window) = lock(&self.windows).windows.get_mut(&geometry.wid) {
            window.bounds = geometry.rect;
        }
    }

    pub(crate) fn input_bounds(&self, id: WindowId) -> Option<DesktopRect> {
        lock(&self.windows)
            .windows
            .get(&id)
            .map(|window| window.bounds)
    }

    /// The topmost window at a screen point, its owner and the point within it.
    pub fn window_at(&'static self, point: Point) -> Option<(WindowId, ConnectionId, Point)> {
        if !point.x.is_finite() || !point.y.is_finite() {
            return None;
        }
        let hit: Hit = self.request(ClientMessage::WindowAt {
            point: DesktopPoint::new(point.x.floor() as i32, point.y.floor() as i32),
        })?;
        let local = Point {
            x: point.x - f64::from(hit.origin.x),
            y: point.y - f64::from(hit.origin.y),
        };
        Some((hit.wid, hit.owner, local))
    }

    /// A window's bounds as WindowServer has them.
    pub fn window_bounds(&'static self, id: WindowId) -> Option<DesktopRect> {
        cached_reply(
            &self.windows,
            id,
            |window| &mut window.geometry,
            || self.request(ClientMessage::WindowBounds { wid: id }),
        )
        .map(|geometry| geometry.rect)
    }

    /// Whether a window is ordered in. `false` if it is unknown.
    pub fn window_is_ordered(&'static self, id: WindowId) -> bool {
        self.window_metadata(id)
            .is_some_and(|window| window.ordered)
    }

    /// A window's backing store type, buffered if it is unknown.
    pub fn window_backing_type(&'static self, id: WindowId) -> BackingType {
        self.window_metadata(id)
            .map_or(BackingType::Buffered, |window| window.backing_type)
    }

    /// Whether a window is opaque, `true` if it is unknown.
    pub fn window_opaque(&'static self, id: WindowId) -> bool {
        self.window_metadata(id).is_none_or(|window| window.opaque)
    }

    /// A window's level, normal if it is unknown.
    pub fn window_level(&'static self, id: WindowId) -> WindowLevel {
        self.window_metadata(id)
            .map_or_else(WindowLevel::default, |window| window.level)
    }

    /// A window's backing scale, 1 if it is unknown.
    pub fn window_resolution(&'static self, id: WindowId) -> PixelScale {
        self.window_metadata(id)
            .map_or_else(|| PixelScale::new(1.0), |window| window.resolution)
    }

    /// A window's tags, none if it is unknown.
    pub fn window_tags(&'static self, id: WindowId) -> WindowTags {
        self.window_metadata(id)
            .map_or_else(WindowTags::default, |window| window.tags)
    }

    fn window_metadata(&'static self, id: WindowId) -> Option<Metadata> {
        cached_reply(
            &self.windows,
            id,
            |window| &mut window.metadata,
            || self.request(ClientMessage::WindowMetadata { wid: id }),
        )
    }

    /// Declare a window opaque or not.
    pub fn set_window_opaque(&'static self, id: WindowId, opaque: bool) {
        self.send(ClientMessage::WindowOpacity { wid: id, opaque });
    }

    /// Move a window to another level.
    pub fn set_window_level(&'static self, id: WindowId, level: WindowLevel) {
        self.level_locally(id, level);
        self.send(ClientMessage::Level { wid: id, level });
    }

    /// What a window's level changes in this process, without telling WindowServer.
    fn level_locally(&self, id: WindowId, level: WindowLevel) {
        if let Some(window) = lock(&self.windows).windows.get_mut(&id) {
            window.popup_level = level == WindowLevel::PopUpMenu;
        }
    }

    /// Whether this process made the window and has not released it.
    pub fn owns_window(&self, id: WindowId) -> bool {
        lock(&self.windows).windows.contains_key(&id)
    }

    /// Start a transaction: an empty buffer for the object at `address`.
    pub fn transaction_create(&self, address: usize) {
        lock(&self.transactions).create(address);
    }

    /// Add an operation to a transaction. Nothing happens until it is committed: not here, and not
    /// in WindowServer.
    /// `false` if the transaction is unknown (or full) and the operation was dropped.
    pub fn transaction_add(&self, address: usize, operation: Operation) -> bool {
        lock(&self.transactions).add(address, operation)
    }

    /// Commit a transaction: apply what its operations change in this process in order, then send
    /// them to WindowServer as one message, which applies them as one step. An unknown or empty
    /// transaction does nothing.
    /// Returns how many operations it sent, or `None` for an unknown transaction.
    pub fn transaction_commit(&'static self, address: usize) -> Option<usize> {
        let operations = lock(&self.transactions).take(address)?;
        if operations.is_empty() {
            return Some(0);
        }
        let mut groups_changed = false;
        for &operation in &operations {
            match operation {
                Operation::SetLevel { wid, level } => self.level_locally(wid, level),
                Operation::Order { wid, place, .. } => self.order_locally(wid, place),
                Operation::OrderGroup { wid, place, .. } => {
                    self.order_locally(wid, place);
                    groups_changed = true;
                }
                Operation::Reset { .. } => groups_changed = true,
            }
        }
        let payload = transaction::encode(&operations);
        let message = ClientMessage::Transaction {
            len: payload.len() as u32,
        };
        lock(&self.client).send_with_payload(self, message, &payload);
        // After the write, for the reason given in `send`. A group order can change windows the
        // transaction does not name, so then no window's cached answer is kept.
        let mut windows = lock(&self.windows);
        if groups_changed {
            windows.forget_all_replies();
        }
        for operation in &operations {
            windows.invalidate_for(operation);
        }
        Some(operations.len())
    }

    /// Tell WindowServer one of the properties that make a window fade out when it is ordered out
    /// (`SLSSetWindowProperty`). The fade is WindowServer's: SkyLight keeps nothing.
    pub fn set_window_fade(&'static self, id: WindowId, property: FadeProperty) {
        self.send(ClientMessage::WindowFade { wid: id, property });
    }

    /// Tell WindowServer what the app's menu bar looks like (`SLSSetMenuBars`). WindowServer keeps
    /// the record and draws it when the app owns the bar; SkyLight decides nothing from it.
    pub fn set_menu_bars(&'static self, record: MenuBarRecord) {
        lock(&self.windows).menu_bar_windows = [record.image_window, record.inactive_image_window];
        self.send(ClientMessage::MenuBars(record));
    }

    /// Set a window's backing scale.
    pub fn set_window_resolution(&'static self, id: WindowId, resolution: PixelScale) {
        if !resolution.get().is_finite() || resolution.get() <= 0.0 {
            return;
        }
        let scale = self.display_config().window_scale(resolution);
        if let Some(window) = lock(&self.windows).windows.get_mut(&id)
            && window.scale != scale
        {
            window.scale = scale;
        }
        self.send(ClientMessage::WindowResolution {
            wid: id,
            resolution,
        });
    }

    /// Set or clear the tag bits `tags` names.
    pub fn update_window_tags(&'static self, id: WindowId, tags: WindowTags, change: TagChange) {
        self.send(ClientMessage::WindowTags {
            wid: id,
            mask: tags,
            clear: change == TagChange::Clear,
        });
    }

    /// Set the `CAContext` whose layer tree fills the window.
    pub fn set_window_layer(&self, id: WindowId, context: Option<CaContext>) {
        // Release the replaced context, or one for an unknown window, after the
        // registry unlocks. Deallocating a CAContext may call back into SkyLight.
        let unused = {
            let mut state = lock(&self.windows);
            match state.windows.get_mut(&id) {
                Some(window) => std::mem::replace(&mut window.layer_context, context),
                None => context,
            }
        };
        drop(unused);
    }

    /// Forget a window and tell WindowServer to remove it.
    pub fn release_window(&'static self, id: WindowId) {
        let removed = lock(&self.windows).windows.remove(&id);
        drop(removed);
        self.send(ClientMessage::Release { wid: id });
    }

    /// A fresh bitmap context backed by the window's pixels. An unknown window
    /// gets a private one of the default size.
    pub fn window_bitmap_context(&self, id: WindowId) -> Option<cf::Object> {
        let bitmap = {
            let mut state = lock(&self.windows);
            if let Some(window) = state.windows.get_mut(&id) {
                Some(bitmap(window, id)?.clone())
            } else {
                None
            }
        };
        let bitmap = bitmap.or_else(|| Bitmap::new(DEFAULT_SIZE, PixelScale::new(1.0), None))?;
        bitmap.drawing_context()
    }

    /// Render a window and send the frame to WindowServer.
    pub fn flush_window(&'static self, id: WindowId) {
        self.flush_frame(id, Publish::Always);
    }

    /// Render and publish a window. With [`Publish::IfChanged`], a frame equal
    /// to the published one is not published, so an idle surface window sends
    /// nothing.
    ///
    /// Passes that look for change draw without shadows, since a changing
    /// window needs frames more than it needs a shadow. Once a pass finds
    /// nothing new it draws the settled frame in full.
    fn flush_frame(&'static self, id: WindowId, publish: Publish) -> Flushed {
        if RENDERING.replace(true) {
            return Flushed::Nothing;
        }
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                RENDERING.set(false);
            }
        }
        let _reset = Reset;
        let _render = lock(&self.render);
        let detail = match publish {
            Publish::Always | Publish::IfChangedFull => Detail::Full,
            Publish::IfChanged => Detail::Fast,
        };
        let flushed = self.render_frame(id, publish, detail);
        if flushed == Flushed::Unchanged
            && detail == Detail::Fast
            && self.window_field(id, false, |window| window.degraded)
        {
            return self.render_frame(id, publish, Detail::Full);
        }
        flushed
    }

    fn render_frame(&'static self, id: WindowId, publish: Publish, detail: Detail) -> Flushed {
        self.resolve_surfaces(id);
        let snapshot = lock(&self.windows).windows.get_mut(&id).and_then(|window| {
            let layer = window.layer_context.clone();
            let surfaces: Vec<_> = window
                .surfaces
                .visible()
                .filter_map(|surface| Some((surface.bounds, surface.context.clone()?)))
                .collect();
            if (layer.is_none() && surfaces.is_empty()) || window.bounds.size.is_empty() {
                return None;
            }
            Some((
                layer,
                window.popup_level,
                surfaces,
                bitmap(window, id)?.clone(),
                window.generation,
            ))
        });
        let mut rendered = None;
        let mut render_us = 0;
        if let Some((layer, popup, surfaces, bitmap, generation)) = snapshot {
            tracing::debug!(
                wid = id.0,
                scale = bitmap.scale.get(),
                surfaces = surfaces.len(),
                "rendering window"
            );
            let started = Instant::now();
            bitmap.render(layer.as_ref(), popup, &surfaces, detail);
            render_us = started.elapsed().as_micros() as u64;
            rendered = Some(generation);
        }
        let message = {
            let mut state = lock(&self.windows);
            let Some(window) = state.windows.get_mut(&id) else {
                return Flushed::Nothing;
            };
            let Some(bitmap) = &window.bitmap else {
                return Flushed::Nothing;
            };
            if rendered.is_some_and(|generation| generation != window.generation)
                || !bitmap.matches(window.bounds.size, window.scale)
            {
                return Flushed::Nothing;
            }
            let started = Instant::now();
            let unchanged = publish != Publish::Always && !bitmap.changed();
            let compare_us = started.elapsed().as_micros() as u64;
            if unchanged {
                if detail == Detail::Full {
                    window.degraded = false;
                }
                return Flushed::Unchanged;
            }
            let started = Instant::now();
            if !bitmap.publish(id) {
                return Flushed::Nothing;
            }
            tracing::debug!(
                wid = id.0,
                width = bitmap.size.width,
                height = bitmap.size.height,
                ?detail,
                render_us,
                compare_us,
                publish_us = started.elapsed().as_micros() as u64,
                "frame timing"
            );
            window.flush_sequence = window.flush_sequence.wrapping_add(1);
            window.degraded = detail == Detail::Fast;
            ClientMessage::Flush {
                wid: id,
                size: bitmap.size,
                stride: bitmap.stride(),
                generation: window.generation,
                frame: window.flush_sequence,
            }
        };
        self.send(message);
        Flushed::Published
    }

    /// Flush every window that has something to render.
    pub fn repaint_windows(&'static self) {
        for id in self.windows_matching(|_, window| {
            window.layer_context.is_some() || window.surfaces.has_visible()
        }) {
            self.flush_window(id);
        }
    }

    /// Repaint only the windows a menu can change, publishing the ones that changed. Menu tracking
    /// redraws a highlight per pointer move, so the desktop and the app's large windows are
    /// published only every quarter second instead. A menu window is one at the pop-up menu level, a
    /// status pop-up or the menu bar.
    pub fn repaint_menu_windows(&'static self) {
        let image = self.menu_bar_image();
        let is_menu = |id: WindowId, window: &Window| window.popup_level || id == image;
        for id in self.windows_matching(|id, window| {
            is_menu(id, window) && (window.layer_context.is_some() || window.surfaces.has_visible())
        }) {
            self.flush_frame(id, Publish::IfChangedFull);
        }
        // The app's large windows still change while a menu is open, but not per pointer move.
        let now = Instant::now();
        if LARGE_PUBLISHED
            .get()
            .is_some_and(|at| at.elapsed() < LARGE_PUBLISH_INTERVAL)
        {
            return;
        }
        LARGE_PUBLISHED.set(Some(now));
        for id in self.windows_matching(|id, window| {
            !is_menu(id, window)
                && (window.layer_context.is_some() || window.surfaces.has_visible())
        }) {
            self.flush_frame(id, Publish::IfChanged);
        }
    }

    fn windows_matching(&self, select: impl Fn(WindowId, &Window) -> bool) -> Vec<WindowId> {
        lock(&self.windows)
            .windows
            .iter()
            .filter_map(|(&id, window)| select(id, window).then_some(id))
            .collect()
    }

    /// Whether the window is one the app named as holding its menu bar, which is never on screen.
    pub(crate) fn is_menu_bar_window(&self, id: WindowId) -> bool {
        id != WindowId::NONE && lock(&self.windows).menu_bar_windows.contains(&id)
    }

    /// The window the app last named as its menu bar image, or [`WindowId::NONE`].
    fn menu_bar_image(&self) -> WindowId {
        lock(&self.windows).menu_bar_windows[0]
    }

    /// Repaint only windows that have ordered-in bound surfaces, publishing only
    /// frames that changed. Returns the windows rendered and the frames published.
    pub fn repaint_surfaces(&'static self) -> (usize, usize) {
        let (mut rendered, mut published) = (0, 0);
        for id in self.windows_matching(|_, window| window.surfaces.has_visible()) {
            match self.flush_frame(id, Publish::IfChanged) {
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

    /// Whether any window has a visible surface.
    pub fn has_surface_windows(&self) -> bool {
        lock(&self.windows)
            .windows
            .values()
            .any(|window| window.surfaces.has_visible())
    }

    /// Observe at the fast interval again after a surface or window change.
    pub(crate) fn reset_observer_backoff(&self) {
        lock(&self.observer.state).backoff.reset();
    }

    fn install_observer(&'static self) {
        self.observer.installed.get_or_init(|| {
            let dispatch = tracing::dispatcher::get_default(Clone::clone);
            let installed = darwin::observe_before_waiting(OBSERVER_ORDER, move || {
                tracing::dispatcher::with_default(&dispatch, || self.observer_tick())
            });
            tracing::info!(installed, "surface run-loop observer");
        });
    }

    fn observer_tick(&'static self) {
        if !self.has_surface_windows() {
            return;
        }
        let (due, delay) = {
            let mut state = lock(&self.observer.state);
            let interval = state.backoff.interval();
            let now = Instant::now();
            let due = state
                .last_pass
                .map_or(now, |last| (last + interval).max(now + PASS_GAP));
            if state.pending.is_some_and(|pending| pending <= due) {
                return;
            }
            state.pending = Some(due);
            (due, due - now)
        };
        let dispatch = tracing::dispatcher::get_default(Clone::clone);
        darwin::main_after(
            move || {
                tracing::dispatcher::with_default(&dispatch, || {
                    {
                        let mut state = lock(&self.observer.state);
                        // An earlier pass has replaced this one.
                        if state.pending != Some(due) {
                            return;
                        }
                        state.pending = None;
                        state.last_pass = Some(Instant::now());
                    }
                    darwin::autorelease_pool(|| self.observer_pass());
                })
            },
            // Cut to whole milliseconds, so the pass may start up to 1 ms before it is due.
            Duration::from_millis(delay.as_millis() as u64),
        );
    }

    fn observer_pass(&'static self) {
        let (rendered, published) = self.repaint_surfaces();
        let mut state = lock(&self.observer.state);
        let next = state.backoff.record(published > 0);
        tracing::debug!(
            rendered,
            published,
            next_interval_ms = next.as_millis() as u64,
            "surface observer pass"
        );
        state.stats.record(published);
        let epoch = *state.epoch.get_or_insert_with(Instant::now);
        if let Some(summary) = state.stats.summary(epoch.elapsed()) {
            tracing::info!(
                passes = summary.passes,
                published = summary.published,
                skipped = summary.skipped,
                interval_ms = next.as_millis() as u64,
                "surface observer summary"
            );
        }
    }

    fn with_surfaces<R>(
        &self,
        id: WindowId,
        operation: impl FnOnce(&mut Surfaces<CaContext>) -> R,
    ) -> Result<R, Error> {
        lock(&self.windows)
            .windows
            .get_mut(&id)
            .map(|window| operation(&mut window.surfaces))
            .ok_or(Error::UnknownWindow)
    }

    /// Add an empty, ordered-out surface on top of a window's surfaces.
    ///
    /// # Errors
    /// [`Error::UnknownWindow`] if the app has no such window.
    pub fn add_surface(&self, id: WindowId) -> Result<SurfaceId, Error> {
        let surface = self.with_surfaces(id, Surfaces::add)?;
        tracing::info!(wid = id.0, sid = surface.0, "added surface");
        Ok(surface)
    }

    /// Remove a surface from a window.
    ///
    /// # Errors
    /// [`Error::UnknownWindow`] or [`Error::UnknownSurface`].
    pub fn remove_surface(&'static self, id: WindowId, surface: SurfaceId) -> Result<(), Error> {
        // The context is released here, after the registry lock is gone.
        let removed = self.with_surfaces(id, |surfaces| surfaces.remove(surface))??;
        drop(removed);
        tracing::info!(wid = id.0, sid = surface.0, "removed surface");
        self.reset_observer_backoff();
        self.schedule_repaint();
        Ok(())
    }

    /// Place a surface within its window, in points from the top left.
    ///
    /// # Errors
    /// [`Error::UnknownWindow`] or [`Error::UnknownSurface`].
    pub fn set_surface_bounds(
        &'static self,
        id: WindowId,
        surface: SurfaceId,
        bounds: Rect,
    ) -> Result<(), Error> {
        self.with_surfaces(id, |surfaces| surfaces.set_bounds(surface, bounds))??;
        tracing::debug!(wid = id.0, sid = surface.0, ?bounds, "surface bounds");
        self.reset_observer_backoff();
        self.schedule_repaint();
        Ok(())
    }

    /// The bounds of a surface within its window.
    ///
    /// # Errors
    /// [`Error::UnknownWindow`] or [`Error::UnknownSurface`].
    pub fn surface_bounds(&self, id: WindowId, surface: SurfaceId) -> Result<Rect, Error> {
        self.with_surfaces(id, |surfaces| surfaces.get(surface).map(|s| s.bounds))?
    }

    /// Record whether a surface is opaque.
    ///
    /// # Errors
    /// [`Error::UnknownWindow`] or [`Error::UnknownSurface`].
    pub fn set_surface_opaque(
        &self,
        id: WindowId,
        surface: SurfaceId,
        opaque: bool,
    ) -> Result<(), Error> {
        self.with_surfaces(id, |surfaces| surfaces.set_opaque(surface, opaque))?
    }

    /// Whether a surface was recorded as opaque.
    ///
    /// # Errors
    /// [`Error::UnknownWindow`] or [`Error::UnknownSurface`].
    pub fn surface_opaque(&self, id: WindowId, surface: SurfaceId) -> Result<bool, Error> {
        self.with_surfaces(id, |surfaces| surfaces.get(surface).map(|s| s.opaque))?
    }

    /// Record the scale a surface asks for.
    ///
    /// # Errors
    /// [`Error::UnknownWindow`] or [`Error::UnknownSurface`].
    pub fn set_surface_resolution(
        &self,
        id: WindowId,
        surface: SurfaceId,
        resolution: PixelScale,
    ) -> Result<(), Error> {
        self.with_surfaces(id, |surfaces| surfaces.set_resolution(surface, resolution))?
    }

    /// The scale a surface asked for.
    ///
    /// # Errors
    /// [`Error::UnknownWindow`] or [`Error::UnknownSurface`].
    pub fn surface_resolution(
        &self,
        id: WindowId,
        surface: SurfaceId,
    ) -> Result<PixelScale, Error> {
        self.with_surfaces(id, |surfaces| surfaces.get(surface).map(|s| s.resolution))?
    }

    /// Restack a surface relative to another, or order it out.
    ///
    /// # Errors
    /// [`Error::UnknownWindow`], [`Error::UnknownSurface`] or
    /// [`Error::InvalidPlacement`].
    pub fn order_surface(
        &'static self,
        id: WindowId,
        surface: SurfaceId,
        place: SurfacePlace,
        relative: SurfaceId,
    ) -> Result<(), Error> {
        self.with_surfaces(id, |surfaces| surfaces.order(surface, place, relative))??;
        tracing::debug!(
            wid = id.0,
            sid = surface.0,
            place = i32::from(place),
            relative = relative.0,
            "ordered surface"
        );
        self.reset_observer_backoff();
        self.schedule_repaint();
        Ok(())
    }

    /// Bind a `CAContext` to a surface, so the renderer draws its layer tree.
    ///
    /// # Errors
    /// [`Error::UnknownWindow`] or [`Error::UnknownSurface`].
    pub fn bind_surface(
        &'static self,
        id: WindowId,
        surface: SurfaceId,
        binding: Binding,
    ) -> Result<(), Error> {
        let target = match binding {
            Binding::Context(target) => target,
            Binding::Unsupported { kind, target } => {
                tracing::info!(
                    wid = id.0,
                    sid = surface.0,
                    kind,
                    target,
                    "surface bind kind not supported"
                );
                return self.with_surfaces(id, |surfaces| surfaces.get(surface).map(drop))?;
            }
        };
        let context = (target != ContextId::default())
            .then(|| CaContext::find(target.0))
            .flatten();
        let found = context.is_some();
        // Released after the registry lock is gone: deallocating a CAContext can
        // call back into SkyLight.
        let replaced = self
            .with_surfaces(id, |surfaces| surfaces.bind(surface, target, context))
            .flatten();
        tracing::info!(
            wid = id.0,
            sid = surface.0,
            context_id = target.0,
            found,
            ok = replaced.is_ok(),
            "bound surface"
        );
        drop(replaced?);
        if target != ContextId::default() {
            self.install_observer();
        }
        self.reset_observer_backoff();
        self.schedule_repaint();
        Ok(())
    }

    /// Attach contexts that were bound before QuartzCore listed them.
    fn resolve_surfaces(&self, id: WindowId) {
        let Ok(pending) = self.with_surfaces(id, |surfaces| surfaces.unresolved()) else {
            return;
        };
        for (surface, target) in pending {
            if let Some(context) = CaContext::find(target.0) {
                tracing::info!(
                    wid = id.0,
                    sid = surface.0,
                    context_id = target.0,
                    "resolved surface context"
                );
                drop(self.with_surfaces(id, |surfaces| surfaces.resolve(surface, target, context)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window() -> Window {
        Window {
            bounds: DEFAULT_BOUNDS,
            geometry: None,
            metadata: None,
            cache_epoch: 0,
            scale: PixelScale::default(),
            generation: 0,
            status_item: false,
            popup_level: false,
            ordered: false,
            layer_context: None,
            surfaces: Surfaces::new(),
            bitmap: None,
            flush_sequence: 0,
            degraded: false,
        }
    }

    fn skylight_with(ids: &[u32]) -> &'static SkyLight {
        let skylight: &'static SkyLight = Box::leak(Box::new(SkyLight::new()));
        for &id in ids {
            lock(&skylight.windows)
                .windows
                .insert(WindowId(id), window());
        }
        skylight
    }

    // There is no WindowServer here: the messages the calls send are dropped.
    #[test]
    fn a_menu_is_open_while_a_pop_up_level_window_is_ordered_in() {
        let skylight = skylight_with(&[1, 2]);
        assert!(!skylight.menu_tracking());
        skylight.set_window_level(WindowId(1), WindowLevel::PopUpMenu);
        assert!(
            !skylight.menu_tracking(),
            "a level alone is not an open menu"
        );
        skylight.order_window(WindowId(2), OrderPlace::Above, WindowId::NONE);
        assert!(
            !skylight.menu_tracking(),
            "an ordinary window is not a menu"
        );
        skylight.order_window(WindowId(1), OrderPlace::Above, WindowId::NONE);
        assert!(skylight.menu_tracking());
        skylight.order_window(WindowId(1), OrderPlace::Out, WindowId::NONE);
        assert!(!skylight.menu_tracking());
        skylight.order_window(WindowId(1), OrderPlace::Front, WindowId::NONE);
        assert!(skylight.menu_tracking());
        skylight.release_window(WindowId(1));
        assert!(!skylight.menu_tracking(), "a released window is gone");
    }

    #[test]
    fn a_transaction_changes_nothing_until_it_is_committed_and_then_in_order() {
        let skylight = skylight_with(&[1, 2]);
        let (menu, other) = (WindowId(1), WindowId(2));
        skylight.transaction_create(0x40);
        skylight.transaction_add(
            0x40,
            Operation::SetLevel {
                wid: menu,
                level: WindowLevel::PopUpMenu,
            },
        );
        skylight.transaction_add(
            0x40,
            Operation::Order {
                wid: menu,
                place: OrderPlace::Above,
                relative: WindowId::NONE,
            },
        );
        assert!(
            !skylight.menu_tracking(),
            "nothing happens as operations are added"
        );
        skylight.transaction_commit(0x40);
        assert!(skylight.menu_tracking());
        // The buffer is drained: committing again does nothing, and a group order out ends the menu.
        skylight.transaction_commit(0x40);
        skylight.transaction_create(0x40);
        skylight.transaction_add(
            0x40,
            Operation::OrderGroup {
                wid: menu,
                place: OrderPlace::Out,
                relative: WindowId::NONE,
            },
        );
        skylight.transaction_add(0x40, Operation::Reset { wid: other });
        assert!(skylight.menu_tracking());
        skylight.transaction_commit(0x40);
        assert!(!skylight.menu_tracking());
        // An unknown transaction is ignored.
        skylight.transaction_add(0x99, Operation::Reset { wid: other });
        skylight.transaction_commit(0x99);
    }

    #[test]
    fn only_ordering_out_an_open_menu_ends_a_menu() {
        let skylight = skylight_with(&[1, 2]);
        skylight.set_window_level(WindowId(1), WindowLevel::PopUpMenu);
        assert!(
            !skylight.ends_menu(WindowId(1), OrderPlace::Out),
            "not ordered in yet"
        );
        skylight.order_window(WindowId(1), OrderPlace::Above, WindowId::NONE);
        skylight.order_window(WindowId(2), OrderPlace::Above, WindowId::NONE);
        assert!(!skylight.ends_menu(WindowId(1), OrderPlace::Above));
        assert!(
            !skylight.ends_menu(WindowId(2), OrderPlace::Out),
            "an ordinary window"
        );
        assert!(skylight.ends_menu(WindowId(1), OrderPlace::Out));
        // A window ordered out twice, as HIToolbox does, ends it only once.
        skylight.order_window(WindowId(1), OrderPlace::Out, WindowId::NONE);
        assert!(!skylight.ends_menu(WindowId(1), OrderPlace::Out));
    }

    #[test]
    fn settling_repaints_belong_to_the_last_menu_event() {
        let skylight = skylight_with(&[1, 2]);
        skylight.set_window_level(WindowId(1), WindowLevel::PopUpMenu);
        skylight.set_window_level(WindowId(2), WindowLevel::PopUpMenu);
        let epoch = || skylight.settle_epoch.load(Ordering::Acquire);
        skylight.order_window(WindowId(1), OrderPlace::Above, WindowId::NONE);
        // HIToolbox switches menus with an order-out and an order-in: the out starts a set of passes
        // (the schedule needs the main queue, so count the epoch only) and the in cancels it.
        let first = epoch();
        assert!(skylight.settling_current(first));
        skylight.ends_menu(WindowId(1), OrderPlace::Out);
        skylight.settle_epoch.fetch_add(1, Ordering::AcqRel);
        let after_close = epoch();
        assert!(!skylight.settling_current(first));
        skylight.order_window(WindowId(2), OrderPlace::Above, WindowId::NONE);
        assert!(
            !skylight.settling_current(after_close),
            "opening a menu cancels the passes"
        );
        let reopened = epoch();
        assert!(skylight.settling_current(reopened));
        // An ordinary window changes nothing.
        let skylight = skylight_with(&[3]);
        let before = skylight.settle_epoch.load(Ordering::Acquire);
        skylight.order_window(WindowId(3), OrderPlace::Above, WindowId::NONE);
        assert_eq!(skylight.settle_epoch.load(Ordering::Acquire), before);
    }

    #[test]
    fn ordering_front_conditionally_orders_a_window_that_is_already_in() {
        let skylight = skylight_with(&[1]);
        let ordered = || skylight.window_field(WindowId(1), false, |window| window.ordered);
        skylight.order_front_conditionally(WindowId(1));
        assert!(ordered());
        skylight.order_front_conditionally(WindowId(1));
        assert!(ordered());
        skylight.order_window(WindowId(1), OrderPlace::Out, WindowId::NONE);
        assert!(!ordered());
        // An unknown window is ordered through the server and changes nothing here.
        skylight.order_front_conditionally(WindowId(99));
    }

    fn geometry(wid: u32, x: i32) -> Geometry {
        Geometry {
            wid: WindowId(wid),
            rect: DesktopRect::new(x, 0, 10, 10),
        }
    }

    fn metadata(wid: u32) -> Metadata {
        Metadata {
            wid: WindowId(wid),
            level: WindowLevel::default(),
            backing_type: BackingType::Buffered,
            ordered: false,
            opaque: true,
            owner: ConnectionId(1),
            tags: WindowTags::default(),
            resolution: PixelScale::new(1.0),
        }
    }

    /// A registry holding window 1 with both replies cached.
    fn cached_registry() -> Mutex<Registry> {
        let mut registry = Registry::default();
        let mut cached = window();
        cached.geometry = Some(geometry(1, 0));
        cached.metadata = Some(metadata(1));
        registry.windows.insert(WindowId(1), cached);
        Mutex::new(registry)
    }

    fn cached(registry: &Mutex<Registry>) -> (bool, bool) {
        let state = lock(registry);
        let window = &state.windows[&WindowId(1)];
        (window.geometry.is_some(), window.metadata.is_some())
    }

    #[test]
    fn a_repeated_query_makes_one_request() {
        let registry = Mutex::new(Registry::default());
        lock(&registry).windows.insert(WindowId(1), window());
        let mut requests = 0;
        for _ in 0..3 {
            let reply = cached_reply(
                &registry,
                WindowId(1),
                |window| &mut window.geometry,
                || {
                    requests += 1;
                    Some(geometry(1, 5))
                },
            );
            assert_eq!(reply, Some(geometry(1, 5)));
        }
        assert_eq!(requests, 1);
        // The two replies are cached apart, and a failed request keeps nothing.
        let none = cached_reply(
            &registry,
            WindowId(1),
            |window| &mut window.metadata,
            || None,
        );
        assert_eq!((none, cached(&registry)), (None, (true, false)));
    }

    #[test]
    fn a_window_the_process_does_not_own_is_never_cached() {
        let registry = cached_registry();
        let mut requests = 0;
        for _ in 0..3 {
            let reply = cached_reply(
                &registry,
                WindowId(77),
                |window| &mut window.geometry,
                || {
                    requests += 1;
                    Some(geometry(77, 0))
                },
            );
            assert_eq!(reply, Some(geometry(77, 0)));
        }
        assert_eq!(requests, 3);
        assert!(!lock(&registry).windows.contains_key(&WindowId(77)));
    }

    #[test]
    fn every_message_that_can_change_an_answer_drops_both_replies() {
        use ClientMessage as C;
        let wid = WindowId(1);
        let rect = DesktopRect::new(0, 0, 5, 5);
        let messages = [
            C::Shape {
                wid,
                rect,
                keep_origin: false,
            },
            C::Move {
                wid,
                origin: DesktopPoint::new(1, 2),
            },
            C::Order {
                wid,
                place: OrderPlace::Above,
                relative_to: WindowId::NONE,
            },
            C::Title {
                wid,
                title: "x".into(),
            },
            C::Level {
                wid,
                level: WindowLevel::PopUpMenu,
            },
            C::StatusItem {
                wid,
                registered: true,
            },
            C::WindowOpacity { wid, opaque: false },
            C::WindowResolution {
                wid,
                resolution: PixelScale::new(2.0),
            },
            C::WindowTags {
                wid,
                mask: WindowTags::default(),
                clear: false,
            },
            C::Release { wid },
        ];
        for message in messages {
            let registry = cached_registry();
            assert_eq!(cached(&registry), (true, true));
            lock(&registry).invalidate(&message);
            assert_eq!(cached(&registry), (false, false), "{message:?}");
        }
        // These cannot change a window's geometry or metadata, and flushes are the most frequent.
        let flush = C::Flush {
            wid,
            size: sugarplum_models::PixelSize::new(1, 1),
            stride: sugarplum_models::Stride(4),
            generation: 1,
            frame: 1,
        };
        let fade = C::WindowFade {
            wid,
            property: FadeProperty::OnOrderOut(true),
        };
        for message in [
            flush,
            fade,
            C::WindowBounds { wid },
            C::WindowMetadata { wid },
        ] {
            let registry = cached_registry();
            lock(&registry).invalidate(&message);
            assert_eq!(cached(&registry), (true, true), "{message:?}");
        }
        // Another window's message leaves this one alone.
        let registry = cached_registry();
        lock(&registry).invalidate(&C::Release { wid: WindowId(2) });
        assert_eq!(cached(&registry), (true, true));
    }

    #[test]
    fn the_calls_that_send_those_messages_invalidate() {
        let skylight = skylight_with(&[1]);
        let seed = || {
            let mut state = lock(&skylight.windows);
            let cached = state.windows.get_mut(&WindowId(1)).unwrap();
            cached.geometry = Some(geometry(1, 0));
            cached.metadata = Some(metadata(1));
        };
        let dropped = || {
            let state = lock(&skylight.windows);
            let cached = &state.windows[&WindowId(1)];
            cached.geometry.is_none() && cached.metadata.is_none()
        };
        let calls: [(&str, &dyn Fn()); 6] = [
            ("level", &|| {
                skylight.set_window_level(WindowId(1), WindowLevel::Status);
            }),
            ("order", &|| {
                skylight.order_window(WindowId(1), OrderPlace::Above, WindowId::NONE);
            }),
            ("opacity", &|| {
                skylight.set_window_opaque(WindowId(1), false)
            }),
            ("resolution", &|| {
                skylight.set_window_resolution(WindowId(1), PixelScale::new(2.0));
            }),
            ("title", &|| skylight.set_window_title(WindowId(1), "t")),
            ("move", &|| {
                skylight.move_window(WindowId(1), Some(Point { x: 3.0, y: 4.0 }));
            }),
        ];
        for (name, call) in calls {
            seed();
            call();
            assert!(dropped(), "{name}");
        }
    }

    #[test]
    fn a_status_frame_from_the_server_drops_the_replies() {
        let skylight = skylight_with(&[1]);
        {
            let mut state = lock(&skylight.windows);
            let cached = state.windows.get_mut(&WindowId(1)).unwrap();
            cached.geometry = Some(geometry(1, 0));
            cached.metadata = Some(metadata(1));
        }
        skylight.window_status_frame(geometry(1, 900));
        let state = lock(&skylight.windows);
        let cached = &state.windows[&WindowId(1)];
        assert!(cached.geometry.is_none() && cached.metadata.is_none());
    }

    #[test]
    fn a_reply_that_was_in_flight_during_a_mutation_is_not_kept() {
        let registry = cached_registry();
        lock(&registry).forget_replies(WindowId(1));
        let reply = cached_reply(
            &registry,
            WindowId(1),
            |window| &mut window.geometry,
            || {
                // The message goes out while the request waits.
                lock(&registry).invalidate(&ClientMessage::Release { wid: WindowId(1) });
                Some(geometry(1, 5))
            },
        );
        assert_eq!(reply, Some(geometry(1, 5)));
        assert_eq!(cached(&registry), (false, false));
    }
}
