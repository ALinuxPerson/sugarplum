use std::collections::BTreeMap;

use sugarplum_models::display::BYTES_PER_PIXEL;
use sugarplum_models::{
    BackingType, ConnectionId, DesktopRect, DesktopSize, Pid, WindowId, WindowLevel, WindowTags,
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
    pub(crate) backing_size: DesktopSize,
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
            backing_size: DesktopSize::default(),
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
    pub const fn backing_size(&self) -> DesktopSize {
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

    pub(crate) fn is_focusable(&self) -> bool {
        !self.is_menubar() && !self.is_dock() && self.level != WindowLevel::Status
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
    pub(crate) fn pixel_opaque(&self, pixels: Option<&[u8]>, dx: i64, dy: i64) -> bool {
        if !self.is_dock() {
            return true;
        }
        let Some(pixels) = pixels else {
            return false;
        };
        let lw = i64::from(self.rect.size.width);
        let lh = i64::from(self.rect.size.height);
        let bw = i64::from(self.backing_size.width);
        let bh = i64::from(self.backing_size.height);
        if dx < 0 || dy < 0 || dx >= lw || dy >= lh || lw == 0 || lh == 0 || bw == 0 || bh == 0 {
            return false;
        }
        let px_lo = (dx * bw / lw) as usize;
        let px_hi = (((dx + 1) * bw / lw).max(dx * bw / lw + 1).min(bw)) as usize;
        let py_lo = (dy * bh / lh) as usize;
        let py_hi = (((dy + 1) * bh / lh).max(dy * bh / lh + 1).min(bh)) as usize;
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

    /// The left, top, right and bottom of the window's visible area on the
    /// desktop, in points.
    pub(crate) fn pixel_bounds(&self, pixels: &[u8], desktop: DesktopSize) -> Option<[i64; 4]> {
        let stride = self.stride as usize;
        let lw = i64::from(self.rect.size.width);
        let lh = i64::from(self.rect.size.height);
        let bw = i64::from(self.backing_size.width);
        let bh = i64::from(self.backing_size.height);
        if stride == 0 || lw == 0 || lh == 0 || bw == 0 || bh == 0 {
            return None;
        }
        let (x, y) = (i64::from(self.rect.origin.x), i64::from(self.rect.origin.y));
        let left = x.max(0);
        let top = y.max(0);
        let right = (x + lw).min(desktop.width.into());
        let bottom = (y + lh).min(desktop.height.into());
        if left >= right || top >= bottom {
            return None;
        }
        let px_start = ((left - x) * bw / lw) as usize;
        let px_end = (((right - x) * bw) / lw).min(bw) as usize;
        let py_start = ((top - y) * bh / lh) as usize;
        let py_end = (((bottom - y) * bh) / lh).min(bh) as usize;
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
        Some([
            (x + (min_px as i64 * lw) / bw).max(left),
            (y + (min_py as i64 * lh) / bh).max(top),
            (x + (max_px_excl as i64 * lw + bw - 1) / bw).min(right),
            (y + (max_py_excl as i64 * lh + bh - 1) / bh).min(bottom),
        ])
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
