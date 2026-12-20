use std::collections::BTreeMap;

use euclid::Point2D;
use sugarplum_models::display::BYTES_PER_PIXEL;
use sugarplum_models::{
    BackingType, ConnectionId, DesktopBox, DesktopOffset, DesktopRect, DesktopSize, Pid, PixelMap,
    PixelOffset, PixelSize, WindowId, WindowLevel, WindowTags,
};
use sugarplum_protocol::{Geometry, Metadata};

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
    pub(crate) stride: u32,
    pub(crate) level: WindowLevel,
    pub(crate) mapped: bool,
    pub(crate) ordered: Option<bool>,
    pub(crate) backing_type: BackingType,
    pub(crate) opaque: bool,
    pub(crate) resolution: f64,
    pub(crate) tags: WindowTags,
    pub(crate) title: String,
    pub(crate) dirty: bool,
    /// Set after the renderer's first successful texture import.
    pub(crate) presented: bool,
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
            stride: 0,
            level: WindowLevel::default(),
            mapped: false,
            ordered: None,
            backing_type: BackingType::Buffered,
            opaque: true,
            resolution: 1.0,
            tags: WindowTags::default(),
            title: String::new(),
            dirty: false,
            presented: false,
        }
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

    /// Bytes per row of its pixels.
    pub const fn stride(&self) -> u32 {
        self.stride
    }

    /// Whether this is an app's menu bar.
    pub fn is_menubar(&self) -> bool {
        self.title == "Menubar"
    }

    pub(crate) fn is_dock(&self) -> bool {
        self.level == WindowLevel::Dock
    }

    /// Whether the window can be where the keyboard goes: an app window below the Dock's level.
    /// The Dock, menu bar, status items, pop-up menus and overlays are all at or above it. A menu
    /// still gets its clicks, but it never becomes the key target or moves activation.
    pub(crate) fn is_focusable(&self) -> bool {
        !self.is_menubar() && i32::from(self.level) < i32::from(WindowLevel::Dock)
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
        let stride = self.stride as usize;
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
        let stride = self.stride as usize;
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
