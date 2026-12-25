use std::collections::BTreeMap;
use std::time::Duration;

use euclid::{Point2D, Rect, Transform2D};
use sugarplum_models::display::BYTES_PER_PIXEL;
use sugarplum_models::display::backing_size;
use sugarplum_models::{
    BackingType, Bitmap, ConnectionId, Desktop, DesktopBox, DesktopOffset, DesktopRect,
    DesktopSize, HostTime, Pid, PixelMap, PixelOffset, PixelScale, PixelSize, Stride,
    TransformPlacement, WindowId, WindowLevel, WindowLocal, WindowTags,
};
use sugarplum_protocol::{Geometry, Metadata};

use crate::surfaces::{Surface, Surfaces};
use crate::transform::{Transforms, WindowTransform};

/// The most windows one client may hold.
const WINDOW_LIMIT: usize = 64;

/// The first window number handed out.
const FIRST_WINDOW: WindowId = WindowId(100);

/// A window's owning process and number.
pub type WindowKey = (Pid, WindowId);

/// One window and what its app has said about it.
#[derive(Debug)]
pub struct Window {
    pid: Pid,
    wid: WindowId,
    pub(crate) owner: ConnectionId,
    pub(crate) rect: DesktopRect,
    pub(crate) backing_size: PixelSize,
    pub(crate) generation: u32,
    pub(crate) stride: Stride,
    /// Written only by `WindowServer::change_level`, which keeps the stack sorted by it.
    pub(crate) level: WindowLevel,
    pub(crate) mapped: bool,
    pub(crate) ordered: Option<bool>,
    pub(crate) backing_type: BackingType,
    pub(crate) opaque: bool,
    pub(crate) resolution: PixelScale,
    pub(crate) tags: WindowTags,
    pub(crate) title: String,
    pub(crate) dirty: bool,
    /// Set after the renderer's first successful texture import.
    pub(crate) presented: bool,
    /// A status item the bar has no room for: it is neither drawn nor hit.
    pub(crate) status_hidden: bool,
    /// `FadeOnOrderOut`: ordering the window out fades it instead of removing it at once.
    pub(crate) fade_on_order_out: bool,
    /// `FadeDuration`.
    pub(crate) fade_duration: Duration,
    /// The transforms it is drawn with.
    pub(crate) transforms: Transforms,
    pub(crate) surfaces: Surfaces,
    /// Its own level, while a system level is in its place
    /// ([`WindowServer::set_system_level`](crate::WindowServer::set_system_level)).
    pub(crate) own_level: Option<WindowLevel>,
    /// A fade in progress.
    fade: Option<Fade>,
    /// The opacity the app set, which a fade to it is on the way to.
    set_alpha: f32,
    /// The opacity it is drawn with now.
    alpha: f32,
}

/// A window's opacity changing over time.
#[derive(Clone, Copy, Debug)]
struct Fade {
    /// When the first frame of the fade was timed, which the first tick fills in.
    started: Option<HostTime>,
    /// How long it lasts.
    duration: Duration,
    /// The opacity it started at.
    from: f32,
    /// What it is for.
    kind: FadeKind,
}

/// What a fade is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FadeKind {
    /// To the opacity the app set.
    ToSet,
    /// To nothing. The window is logically ordered out (it is not [`mapped`](Window::mapped)), but the renderer still draws it
    /// until the fade is over.
    OrderOut,
}

/// The opacity `elapsed` into a fade of `duration`: `(1 + cos(pi t)) / 2`, the curve of
/// Big Sur's window fade. 1 at the start, 0 at the end.
fn fade_alpha(elapsed: Duration, duration: Duration) -> f32 {
    if duration.is_zero() {
        return 0.0;
    }
    let millis = |time: Duration| time.as_nanos() as f64 / 1_000_000.0;
    let t = (millis(elapsed) / millis(duration)).clamp(0.0, 1.0);
    ((1.0 + (std::f64::consts::PI * t).cos()) / 2.0) as f32
}

impl Window {
    pub(crate) fn new(pid: Pid, wid: WindowId) -> Self {
        Self {
            pid,
            wid,
            owner: ConnectionId::default(),
            rect: DesktopRect::default(),
            backing_size: PixelSize::default(),
            generation: 0,
            stride: Stride(0),
            level: WindowLevel::default(),
            mapped: false,
            ordered: None,
            backing_type: BackingType::Buffered,
            opaque: true,
            resolution: PixelScale::new(1.0),
            tags: WindowTags::default(),
            title: String::new(),
            dirty: false,
            presented: false,
            status_hidden: false,
            fade_on_order_out: false,
            fade_duration: Duration::ZERO,
            transforms: Transforms::default(),
            surfaces: Surfaces::default(),
            own_level: None,
            fade: None,
            set_alpha: 1.0,
            alpha: 1.0,
        }
    }

    /// Its own level, which a [system level](crate::WindowServer::set_system_level) can take the place of.
    pub fn own_level(&self) -> WindowLevel {
        self.own_level.unwrap_or(self.level)
    }

    /// The level it is stacked at.
    pub const fn level(&self) -> WindowLevel {
        self.level
    }

    /// The connection that owns the window: the one that made it.
    pub const fn owner(&self) -> ConnectionId {
        self.owner
    }

    /// Its tags.
    pub const fn tags(&self) -> WindowTags {
        self.tags
    }

    /// The pixels its app draws: its size in points times its resolution.
    pub fn pixel_size(&self) -> PixelSize {
        backing_size(self.rect.size, self.resolution)
    }

    /// Pixels per point its app draws it at.
    pub const fn resolution(&self) -> PixelScale {
        self.resolution
    }

    /// How opaque the renderer draws the window: what its app set, or on the way there or to 0 while it fades.
    pub const fn alpha(&self) -> f32 {
        self.alpha
    }

    /// Whether the window is fading out after being ordered out.
    pub const fn is_fading(&self) -> bool {
        matches!(
            self.fade,
            Some(Fade {
                kind: FadeKind::OrderOut,
                ..
            })
        )
    }

    /// Whether the window's opacity is changing over time, whatever for.
    pub(crate) const fn has_fade(&self) -> bool {
        self.fade.is_some()
    }

    /// Set the window's opacity, between 0 and 1, at once or over `duration`. Returns whether the window is drawn differently
    /// now; if it fades, [`WindowServer::tick`](crate::WindowServer::tick) says when it is.
    ///
    /// Setting it at once ends any fade, and with it an ordered-out window that is still drawn. A window that is not on screen
    /// has nothing to fade, and one fading out goes on doing so: it has the new opacity when it is ordered in again.
    pub(crate) const fn set_alpha(&mut self, alpha: f32, duration: Duration) -> bool {
        self.set_alpha = alpha.clamp(0.0, 1.0);
        if duration.is_zero() {
            let before = self.alpha;
            return self.end_fade() || before.to_bits() != self.alpha.to_bits();
        }
        if self.is_fading() {
            return false;
        }
        if !self.mapped || self.alpha.to_bits() == self.set_alpha.to_bits() {
            self.end_fade();
            return false;
        }
        self.begin_fade(duration, FadeKind::ToSet);
        false
    }

    /// Start fading out from the present opacity, if it is told to and is on screen to fade. Returns whether it did.
    pub(crate) const fn start_fade(&mut self) -> bool {
        if !self.fade_on_order_out || self.fade_duration.is_zero() || !self.mapped {
            return false;
        }
        self.begin_fade(self.fade_duration, FadeKind::OrderOut);
        true
    }

    const fn begin_fade(&mut self, duration: Duration, kind: FadeKind) {
        self.fade = Some(Fade {
            started: None,
            duration,
            from: self.alpha,
            kind,
        });
    }

    /// End a fade at once, at the opacity the app set. Returns whether there was one.
    pub(crate) const fn end_fade(&mut self) -> bool {
        self.alpha = self.set_alpha;
        self.fade.take().is_some()
    }

    /// Move a fade to `now`. Returns whether it ended.
    pub(crate) fn advance_fade(&mut self, now: HostTime) -> bool {
        let Some(fade) = &mut self.fade else {
            return false;
        };
        let started = *fade.started.get_or_insert(now);
        let elapsed = now.saturating_duration_since(started);
        if elapsed >= fade.duration {
            self.end_fade();
            return true;
        }
        let to = match fade.kind {
            FadeKind::ToSet => self.set_alpha,
            FadeKind::OrderOut => 0.0,
        };
        self.alpha = to + (fade.from - to) * fade_alpha(elapsed, fade.duration);
        false
    }

    /// The window's process and number.
    pub const fn key(&self) -> WindowKey {
        (self.pid, self.wid)
    }

    /// The owning process.
    pub const fn pid(&self) -> Pid {
        self.pid
    }

    /// The window number.
    pub const fn wid(&self) -> WindowId {
        self.wid
    }

    /// Where it is and how big, in desktop points. This is the frame its app gave it, which its shape, moves, events and the
    /// window lists go by. A window with transforms is drawn elsewhere: see [`Self::picture`].
    pub const fn rect(&self) -> DesktopRect {
        self.rect
    }

    /// Where to draw it, in desktop points: its frame, scaled and moved by its transforms. It can be smaller than a point. The
    /// picture of a window that is turned, sheared or mirrored is not drawn that way: it is the frame.
    pub fn picture(&self) -> Rect<f64, Desktop> {
        self.transforms
            .picture(self.rect)
            .unwrap_or_else(|| self.rect.to_f64())
    }

    /// The transform from desktop points to the window's own, with all of its transforms in it.
    pub fn main_transform(&self) -> Transform2D<f64, Desktop, WindowLocal> {
        self.transforms.main(self.rect)
    }

    /// The transform the app set with this placement.
    pub fn transform(&self, placement: TransformPlacement) -> Option<WindowTransform> {
        self.transforms.get(placement)
    }

    /// Its surfaces, the topmost first, with those that are not ordered in.
    pub fn surfaces(&self) -> &[Surface] {
        self.surfaces.as_slice()
    }

    /// Size of the latest flushed backing buffer, in pixels.
    pub const fn backing_size(&self) -> PixelSize {
        self.backing_size
    }

    /// Whether the window is on screen as far as the server is concerned: ordered in and given a frame.
    pub const fn is_mapped(&self) -> bool {
        self.mapped
    }

    /// Bytes per row of its pixels.
    pub const fn stride(&self) -> Stride {
        self.stride
    }

    /// The latest frame in `pixels`, what [`Backings::pixels`](crate::Backings::pixels) has for the window. `None` if it
    /// has no frame or `pixels` does not hold all of it.
    pub fn bitmap<'a>(&self, pixels: &'a [u8]) -> Option<Bitmap<'a>> {
        Bitmap::new(pixels, self.backing_size, self.stride)
    }

    /// Whether the window has an alpha channel: its pixels' alpha counts.
    pub const fn has_alpha(&self) -> bool {
        !self.opaque
    }

    /// Whether the window is ordered in: what was last asked of its order, or for a window nobody has ordered, whether
    /// its first frame put it on screen.
    pub fn is_ordered_in(&self) -> bool {
        self.ordered.unwrap_or(self.mapped)
    }

    /// Take a new frame of `size` pixels, `stride` bytes a row: it is drawn at the next redraw, and the window is on
    /// screen unless it was ordered out.
    pub(crate) fn take_frame(&mut self, size: PixelSize, stride: Stride) {
        self.backing_size = size;
        self.stride = stride;
        self.dirty = true;
        if self.ordered != Some(false) {
            self.mapped = true;
        }
    }

    pub(crate) fn is_dock(&self) -> bool {
        self.level == WindowLevel::Dock
    }

    /// Whether the window can be where the keyboard goes: an app window below the Dock's level.
    /// The Dock, menu bar, status items, pop-up menus and overlays are all at or above it. A menu
    /// still gets its clicks, but it never becomes the key target or moves activation.
    pub(crate) fn is_focusable(&self) -> bool {
        i32::from(self.level) < i32::from(WindowLevel::Dock)
    }

    pub(crate) const fn geometry(&self) -> Geometry {
        Geometry {
            wid: self.wid,
            rect: self.rect,
        }
    }

    pub(crate) fn metadata(&self) -> Metadata {
        Metadata {
            wid: self.wid,
            level: self.level,
            backing_type: self.backing_type,
            ordered: self.ordered == Some(true),
            opaque: self.opaque,
            owner: self.owner,
            tags: self.tags,
            resolution: self.resolution,
        }
    }

    /// Whether the window takes a click at this point offset from its top left.
    /// Only the Dock lets clicks through its transparent pixels, and everywhere if `pixels` does not hold its frame.
    pub(crate) fn pixel_opaque(&self, pixels: Option<&[u8]>, offset: DesktopOffset) -> bool {
        if !self.is_dock() {
            return true;
        }
        let Some(bitmap) = pixels.and_then(|pixels| self.bitmap(pixels)) else {
            return false;
        };
        let Some(map) = PixelMap::new(self.rect.size, self.backing_size) else {
            return false;
        };
        let extent = DesktopOffset::new(
            i64::from(self.rect.size.width),
            i64::from(self.rect.size.height),
        );
        if offset.x < 0 || offset.y < 0 || offset.x >= extent.x || offset.y >= extent.y {
            return false;
        }
        let low = map.to_pixels_floor(offset);
        let next = map.to_pixels_floor(offset + DesktopOffset::new(1, 1));
        let backing = map.pixels();
        let (bw, bh) = (i64::from(backing.width), i64::from(backing.height));
        let (px_lo, py_lo) = (low.x as usize, low.y as usize);
        let px_hi = next.x.max(low.x + 1).min(bw) as usize;
        let py_hi = next.y.max(low.y + 1).min(bh) as usize;
        (py_lo..py_hi)
            .any(|py| (px_lo..px_hi).any(|px| bitmap.alpha(px, py).is_some_and(|alpha| alpha != 0)))
    }

    /// The visible area of the window on the desktop, in points. `None` if `pixels` does not hold its frame.
    pub(crate) fn pixel_bounds(&self, pixels: &[u8], desktop: DesktopSize) -> Option<DesktopBox> {
        let bitmap = self.bitmap(pixels)?;
        let map = PixelMap::new(self.rect.size, self.backing_size)?;
        let backing = map.pixels();
        let (bw, bh) = (i64::from(backing.width), i64::from(backing.height));
        let origin =
            DesktopOffset::new(i64::from(self.rect.origin.x), i64::from(self.rect.origin.y));
        let extent = DesktopOffset::new(
            i64::from(self.rect.size.width),
            i64::from(self.rect.size.height),
        );
        let top_left = DesktopOffset::new(origin.x.max(0), origin.y.max(0));
        let bottom_right = DesktopOffset::new(
            (origin.x + extent.x).min(desktop.width.into()),
            (origin.y + extent.y).min(desktop.height.into()),
        );
        if top_left.x >= bottom_right.x || top_left.y >= bottom_right.y {
            return None;
        }
        let start = map.to_pixels_floor(top_left - origin);
        let end = map.to_pixels_floor(bottom_right - origin);
        let (px_start, py_start) = (start.x as usize, start.y as usize);
        let (px_end, py_end) = (end.x.min(bw) as usize, end.y.min(bh) as usize);
        if px_start >= px_end || py_start >= py_end {
            return None;
        }
        let bytes_per_pixel = BYTES_PER_PIXEL as usize;
        let columns = px_start * bytes_per_pixel..px_end * bytes_per_pixel;

        let (mut min_px, mut min_py) = (px_end, py_end);
        let (mut max_px_excl, mut max_py_excl) = (px_start, py_start);
        for py in py_start..py_end {
            let mut alphas = bitmap.row(py)?[columns.clone()][3..]
                .iter()
                .step_by(bytes_per_pixel);
            if let Some(first) = alphas.position(|&alpha| alpha != 0) {
                let last = alphas
                    .rposition(|&alpha| alpha != 0)
                    .map_or(first, |n| first + 1 + n);
                min_px = min_px.min(px_start + first);
                min_py = min_py.min(py);
                max_px_excl = max_px_excl.max(px_start + last + 1);
                max_py_excl = py + 1;
            }
        }
        if min_px >= max_px_excl {
            return None;
        }
        let min = map.to_points_floor(PixelOffset::new(min_px as i64, min_py as i64)) + origin;
        let max =
            map.to_points_ceil(PixelOffset::new(max_px_excl as i64, max_py_excl as i64)) + origin;
        Some(DesktopBox::new(
            Point2D::new(min.x.max(top_left.x), min.y.max(top_left.y)),
            Point2D::new(max.x.min(bottom_right.x), max.y.min(bottom_right.y)),
        ))
    }
}

/// Every window, and the numbers handed out so far.
pub(crate) struct Windows {
    map: BTreeMap<WindowKey, Window>,
    next: WindowId,
}

impl Default for Windows {
    fn default() -> Self {
        Self {
            map: BTreeMap::new(),
            next: FIRST_WINDOW,
        }
    }
}

impl Windows {
    pub fn get(&self, key: WindowKey) -> Option<&Window> {
        self.map.get(&key)
    }

    pub fn get_mut(&mut self, key: WindowKey) -> Option<&mut Window> {
        self.map.get_mut(&key)
    }

    pub fn contains(&self, key: WindowKey) -> bool {
        self.map.contains_key(&key)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Window> {
        self.map.values_mut()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Window> {
        self.map.values()
    }

    /// The window with this number, whichever process owns it.
    pub fn find(&self, wid: WindowId) -> Option<&Window> {
        self.map.values().find(|win| win.wid == wid)
    }

    /// The window at `key`, created empty if it is new.
    pub fn entry(&mut self, key: WindowKey) -> &mut Window {
        self.map
            .entry(key)
            .or_insert_with(|| Window::new(key.0, key.1))
    }

    /// The number for a client's next window. `None` if it holds too many.
    pub fn allocate(&mut self, owner: ConnectionId) -> Option<WindowId> {
        let held = self.map.values().filter(|win| win.owner == owner).count();
        let next = self.next.0.checked_add(1)?;
        if held >= WINDOW_LIMIT {
            return None;
        }
        Some(std::mem::replace(&mut self.next, WindowId(next)))
    }

    pub fn remove(&mut self, key: WindowKey) -> Option<Window> {
        self.map.remove(&key)
    }

    /// Remove a client's windows and report which.
    pub fn remove_owned_by(&mut self, owner: ConnectionId) -> Vec<WindowKey> {
        let keys: Vec<WindowKey> = self
            .map
            .values()
            .filter(|win| win.owner == owner)
            .map(Window::key)
            .collect();
        for key in &keys {
            self.map.remove(key);
        }
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fade_curve_runs_from_one_to_zero_along_a_cosine() {
        let ms = Duration::from_millis;
        let duration = ms(236);
        assert!((fade_alpha(ms(0), duration) - 1.0).abs() < 1e-6);
        assert!((fade_alpha(ms(118), duration) - 0.5).abs() < 1e-6);
        assert!(fade_alpha(ms(236), duration).abs() < 1e-6);
        assert!(
            fade_alpha(ms(1_000), duration).abs() < 1e-6,
            "past the end stays at zero"
        );
        assert!(
            fade_alpha(ms(10), ms(0)).abs() < f32::EPSILON,
            "no duration is over at once"
        );
        // Slow at both ends, fast in the middle.
        assert!(fade_alpha(Duration::from_micros(23_600), duration) > 0.97);
        assert!(fade_alpha(Duration::from_micros(212_400), duration) < 0.03);
    }

    #[test]
    fn a_fade_ends_exactly_at_its_duration() {
        let duration = Duration::from_millis(236);
        let start = Duration::from_secs(1);
        let mut window = Window::new(Pid(1), WindowId(100));
        window.fade_on_order_out = true;
        window.fade_duration = duration;
        window.mapped = true;
        assert!(window.start_fade());
        assert!(
            !window.advance_fade(HostTime::new(start)),
            "the first tick starts it"
        );
        // A time before the start counts as the start.
        assert!(!window.advance_fade(HostTime::new(start - Duration::from_millis(5))));
        assert!((window.alpha() - 1.0).abs() < 1e-6);
        let end = start + duration;
        assert!(!window.advance_fade(HostTime::new(end - Duration::from_nanos(1))));
        assert!(window.is_fading() && window.alpha() < 1e-6);
        assert!(window.advance_fade(HostTime::new(end)));
        assert!(!window.is_fading());
    }

    /// A window on screen.
    fn mapped() -> Window {
        let mut window = Window::new(Pid(1), WindowId(100));
        window.mapped = true;
        window
    }

    fn assert_alpha(window: &Window, want: f32) {
        let alpha = window.alpha();
        assert!((alpha - want).abs() < 1e-6, "{alpha} is not {want}");
    }

    #[test]
    fn an_alpha_without_a_duration_is_set_at_once_and_clamped() {
        let mut window = mapped();
        for (alpha, want) in [(0.5, 0.5), (-3.0, 0.0), (7.0, 1.0)] {
            assert!(window.set_alpha(alpha, Duration::ZERO));
            assert_alpha(&window, want);
        }
        assert!(!window.set_alpha(1.0, Duration::ZERO), "no change");
    }

    #[test]
    fn an_alpha_with_a_duration_fades_from_the_present_one() {
        let ms = |millis: u64| HostTime::new(Duration::from_millis(1000 + millis));
        let duration = Duration::from_millis(200);
        let mut window = mapped();
        window.set_alpha(0.0, Duration::ZERO);
        assert!(!window.set_alpha(1.0, duration), "nothing to draw yet");
        assert!(window.has_fade() && !window.is_fading());
        assert!(!window.advance_fade(ms(0)));
        assert_alpha(&window, 0.0);
        assert!(!window.advance_fade(ms(100)));
        assert_alpha(&window, 0.5);
        // Another one takes over from where it is, and a third without a duration ends it.
        window.set_alpha(0.1, duration);
        assert_alpha(&window, 0.5);
        assert!(!window.advance_fade(ms(120)) && !window.advance_fade(ms(220)));
        assert_alpha(&window, 0.3);
        assert!(window.advance_fade(ms(320)));
        assert_alpha(&window, 0.1);
        window.set_alpha(0.8, duration);
        assert!(window.set_alpha(0.1, Duration::ZERO));
        assert!(!window.has_fade());
        // There is nothing to fade in a window that is not on screen, and nothing between two equal opacities.
        window.set_alpha(0.1, duration);
        assert!(!window.has_fade());
        window.mapped = false;
        window.set_alpha(0.9, duration);
        assert!(!window.has_fade());
        assert_alpha(&window, 0.9);
    }

    #[test]
    fn an_order_out_fade_starts_at_the_set_alpha_and_leaves_it() {
        let ms = |millis: u64| HostTime::new(Duration::from_millis(1000 + millis));
        let mut window = mapped();
        window.fade_on_order_out = true;
        window.fade_duration = Duration::from_millis(200);
        window.set_alpha(0.6, Duration::ZERO);
        assert!(window.start_fade());
        window.mapped = false;
        assert!(!window.advance_fade(ms(0)));
        assert_alpha(&window, 0.6);
        assert!(!window.advance_fade(ms(100)));
        assert_alpha(&window, 0.3);
        // A fade to another opacity does not keep the window on screen.
        window.set_alpha(0.4, Duration::from_millis(900));
        assert!(window.is_fading());
        assert!(window.advance_fade(ms(200)));
        assert_alpha(&window, 0.4);
    }
}
