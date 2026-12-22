use std::collections::BTreeMap;

use euclid::Point2D;
use sugarplum_mig::region::Region;
use sugarplum_mig::window::PropertyValue;
use sugarplum_models::display::BYTES_PER_PIXEL;
use sugarplum_models::{
    BackingType, ColorSpaceId, ConnectionId, DesktopBox, DesktopOffset, DesktopRect, DesktopSize,
    EventMask, Pid, PixelMap, PixelOffset, PixelScale, PixelSize, Stride, WindowId, WindowLevel,
    WindowLocal, WindowTags,
};
use sugarplum_protocol::{Geometry, Metadata};

use crate::mach::ClientBacking;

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
    /// `FadeDuration`, in milliseconds.
    pub(crate) fade_duration_ms: u32,
    /// A fade in progress. The window is logically ordered out (it is not [`mapped`](Self::mapped)),
    /// but the renderer still draws it, with [`Window::alpha`].
    pub(crate) fade: Option<Fade>,
    alpha: f32,
    /// What Apple's SkyLight set over Mach and the server has no other state for, stored so a getter returns it.
    pub(crate) mach: MachWindow,
    /// The memory objects Apple's client draws the window into.
    pub(crate) client_backing: ClientBacking,
}

/// State of a window that only Apple's SkyLight sets, kept typed on the window.
#[derive(Clone, Debug, PartialEq)]
pub struct MachWindow {
    /// `SetWindowOpaqueShape`, in window coordinates; nothing draws from it yet.
    pub opaque_shape: Region<WindowLocal>,
    /// `SetWindowEventShape`, in window coordinates; nothing routes events from it yet.
    pub event_shape: Region<WindowLocal>,
    /// `SetWindowEventMask`; nothing routes events by it yet.
    pub event_mask: EventMask,
    /// `SetWindowIsOneShot`.
    pub one_shot: bool,
    /// `SetWindowColorProfile`: a color space identifier.
    pub color_space: ColorSpaceId,
    /// `PackagesEnableWindowOcclusionNotifications`.
    pub occlusion_notifications: bool,
    /// `SetWindowProperty`, by key. Title and the fade keys also take effect through their own state.
    pub properties: std::collections::BTreeMap<String, PropertyValue>,
    /// `SetWindowShadowParametersWithStretch`: seven words, as sent.
    pub shadow_parameters: [u32; 7],
    /// `WindowSetShadowProperties`: a binary plist, as sent.
    pub shadow_properties: Vec<u8>,
    /// `WindowSetActiveShadowLegacy`.
    pub active_shadow: bool,
    /// `SetWindowHasKeyAppearance`.
    pub key_appearance: bool,
    /// `SetWindowHasMainAppearance`.
    pub main_appearance: bool,
    /// `SetWindowCornerMask`: the parameter bytes and the mask, as sent.
    pub corner_mask: Option<(Vec<u8>, Vec<u8>)>,
    /// `SetWindowRegionInline`: named regions in window coordinates (`kPkgDragRegion`, `kPkgButtonRegion`, ...).
    pub regions: std::collections::BTreeMap<String, Region<WindowLocal>>,
    /// `PackagesSetWindowConstraints`: twelve words, as sent.
    pub constraints: [u32; 12],
}

/// The color space identifier of the Big Sur reference VM's default window color space: what `CreateWindow` and
/// `GetWindowColorProfile` answered in all 80 and 32 recorded replies. A recorded constant.
pub const DEFAULT_COLOR_SPACE: ColorSpaceId = ColorSpaceId(0xdf7d_28d9);

impl Default for MachWindow {
    fn default() -> Self {
        Self {
            opaque_shape: Region::default(),
            event_shape: Region::default(),
            event_mask: EventMask::empty(),
            one_shot: false,
            color_space: DEFAULT_COLOR_SPACE,
            occlusion_notifications: false,
            properties: std::collections::BTreeMap::new(),
            shadow_parameters: [0; 7],
            shadow_properties: Vec::new(),
            active_shadow: false,
            key_appearance: false,
            main_appearance: false,
            corner_mask: None,
            regions: std::collections::BTreeMap::new(),
            constraints: [0; 12],
        }
    }
}

/// A window fading out after it was ordered out.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fade {
    /// When the first frame of the fade was timed, which the first tick fills in.
    pub started_ns: Option<u64>,
    /// How long it lasts.
    pub duration_ms: u32,
}

/// The opacity `elapsed_ms` into a fade of `duration_ms`: `(1 + cos(pi t)) / 2`, the curve of
/// Big Sur's window fade. 1 at the start, 0 at the end.
pub(crate) fn fade_alpha(elapsed_ms: f64, duration_ms: f64) -> f32 {
    if duration_ms <= 0.0 {
        return 0.0;
    }
    let t = (elapsed_ms / duration_ms).clamp(0.0, 1.0);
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
            fade_duration_ms: 0,
            fade: None,
            alpha: 1.0,
            mach: MachWindow::default(),
            client_backing: ClientBacking::default(),
        }
    }

    /// The window's level.
    pub const fn level(&self) -> WindowLevel {
        self.level
    }

    /// What only Apple's SkyLight sets on the window.
    pub const fn mach(&self) -> &MachWindow {
        &self.mach
    }

    /// How opaque the renderer draws the window: 1, or less while it fades out.
    pub const fn alpha(&self) -> f32 {
        self.alpha
    }

    /// Whether the window is fading out after being ordered out.
    pub const fn is_fading(&self) -> bool {
        self.fade.is_some()
    }

    /// Start fading out, if it is told to and is on screen to fade. Returns whether it did.
    pub(crate) const fn start_fade(&mut self) -> bool {
        if !self.fade_on_order_out || self.fade_duration_ms == 0 || !self.mapped {
            return false;
        }
        self.fade = Some(Fade {
            started_ns: None,
            duration_ms: self.fade_duration_ms,
        });
        self.alpha = 1.0;
        true
    }

    /// End a fade at once, at full opacity. Returns whether there was one.
    pub(crate) const fn end_fade(&mut self) -> bool {
        self.alpha = 1.0;
        self.fade.take().is_some()
    }

    /// Move a fade to `now_ns`. Returns whether it ended.
    pub(crate) fn advance_fade(&mut self, now_ns: u64) -> bool {
        let Some(fade) = &mut self.fade else {
            return false;
        };
        let started = *fade.started_ns.get_or_insert(now_ns);
        let elapsed_ms = now_ns.saturating_sub(started) as f64 / 1_000_000.0;
        if elapsed_ms >= f64::from(fade.duration_ms) {
            self.end_fade();
            return true;
        }
        self.alpha = fade_alpha(elapsed_ms, f64::from(fade.duration_ms));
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

    /// Where it is and how big, in desktop points.
    pub const fn rect(&self) -> DesktopRect {
        self.rect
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

    /// Whether the window has an alpha channel: its pixels' alpha counts.
    pub(crate) const fn has_alpha(&self) -> bool {
        !self.opaque
    }

    /// Whether the window is ordered in: what was last asked of its order, or for a window nobody has ordered, whether
    /// its first frame put it on screen.
    pub(crate) fn is_ordered_in(&self) -> bool {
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
    /// Only the Dock lets clicks through its transparent pixels.
    pub(crate) fn pixel_opaque(&self, pixels: Option<&[u8]>, offset: DesktopOffset) -> bool {
        if !self.is_dock() {
            return true;
        }
        let Some(pixels) = pixels else {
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
        let stride = self.stride.bytes();
        let bytes_per_pixel = BYTES_PER_PIXEL as usize;
        for py in py_lo..py_hi {
            let Some(row) = py.checked_mul(stride) else {
                continue;
            };
            for px in px_lo..px_hi {
                let Some(offset) = px
                    .checked_mul(bytes_per_pixel)
                    .and_then(|col| row.checked_add(col))
                    .and_then(|pos| pos.checked_add(3))
                else {
                    continue;
                };
                if pixels.get(offset).is_some_and(|&alpha| alpha != 0) {
                    return true;
                }
            }
        }
        false
    }

    /// The visible area of the window on the desktop, in points.
    pub(crate) fn pixel_bounds(&self, pixels: &[u8], desktop: DesktopSize) -> Option<DesktopBox> {
        let stride = self.stride.bytes();
        let map = PixelMap::new(self.rect.size, self.backing_size)?;
        if stride == 0 {
            return None;
        }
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
        if columns.end > stride {
            return None;
        }

        let (mut min_px, mut min_py) = (px_end, py_end);
        let (mut max_px_excl, mut max_py_excl) = (px_start, py_start);
        for (row_offset, row_pixels) in pixels
            .chunks_exact(stride)
            .skip(py_start)
            .take(py_end - py_start)
            .enumerate()
        {
            let py = py_start + row_offset;
            let mut alphas = row_pixels[columns.clone()][3..]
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
        assert!((fade_alpha(0.0, 236.0) - 1.0).abs() < 1e-6);
        assert!((fade_alpha(118.0, 236.0) - 0.5).abs() < 1e-6);
        assert!(fade_alpha(236.0, 236.0).abs() < 1e-6);
        assert!(
            fade_alpha(1_000.0, 236.0).abs() < 1e-6,
            "past the end stays at zero"
        );
        assert!(
            (fade_alpha(-5.0, 236.0) - 1.0).abs() < 1e-6,
            "before the start stays at one"
        );
        assert!(
            fade_alpha(10.0, 0.0).abs() < f32::EPSILON,
            "no duration is over at once"
        );
        // Slow at both ends, fast in the middle.
        assert!(fade_alpha(23.6, 236.0) > 0.97);
        assert!(fade_alpha(212.4, 236.0) < 0.03);
    }
}
