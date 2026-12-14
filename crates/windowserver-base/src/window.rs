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
            stride: 0,
            level: WindowLevel::default(),
            mapped: false,
            ordered: None,
            backing_type: BackingType::BUFFERED,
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

    /// Where it is and how big.
    pub const fn rect(&self) -> DesktopRect {
        self.rect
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
        self.level == WindowLevel::DOCK
    }

    pub(crate) fn is_focusable(&self) -> bool {
        !self.is_menubar() && !self.is_dock() && self.level != WindowLevel::STATUS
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

    /// Whether the window takes a click at this offset from its top left. Only
    /// the Dock lets clicks through its transparent pixels.
    pub(crate) fn pixel_opaque(&self, pixels: Option<&[u8]>, dx: i64, dy: i64) -> bool {
        if !self.is_dock() {
            return true;
        }
        let (Ok(x), Ok(y)) = (usize::try_from(dx), usize::try_from(dy)) else {
            return false;
        };
        let Some(offset) = y
            .checked_mul(self.stride as usize)
            .and_then(|row| row.checked_add(x.checked_mul(4)?.checked_add(3)?))
        else {
            return false;
        };
        pixels
            .and_then(|pixels| pixels.get(offset))
            .is_some_and(|&alpha| alpha != 0)
    }

    /// The left, top, right and bottom of the window's visible pixels on the
    /// desktop.
    pub(crate) fn pixel_bounds(&self, pixels: &[u8], desktop: DesktopSize) -> Option<[i64; 4]> {
        let stride = self.stride as usize;
        if stride == 0 {
            return None;
        }
        let (x, y) = (i64::from(self.rect.origin.x), i64::from(self.rect.origin.y));
        let left = x.max(0);
        let top = y.max(0);
        let right = (x + i64::from(self.rect.size.width)).min(desktop.width.into());
        let bottom = (y + i64::from(self.rect.size.height)).min(desktop.height.into());
        if left >= right || top >= bottom {
            return None;
        }
        let bytes_per_pixel = BYTES_PER_PIXEL as usize;
        let columns = (left - x) as usize * bytes_per_pixel..(right - x) as usize * bytes_per_pixel;
        if columns.end > stride {
            return None;
        }

        let mut bounds = [right, bottom, left, top];
        for (row, pixels) in (top..bottom).zip(pixels.chunks_exact(stride).skip((top - y) as usize))
        {
            let mut alphas = pixels[columns.clone()][3..].iter().step_by(bytes_per_pixel);
            if let Some(first) = alphas.position(|&alpha| alpha != 0) {
                let last = alphas
                    .rposition(|&alpha| alpha != 0)
                    .map_or(first, |n| first + 1 + n);
                bounds[0] = bounds[0].min(left + first as i64);
                bounds[1] = bounds[1].min(row);
                bounds[2] = bounds[2].max(left + last as i64 + 1);
                bounds[3] = row + 1;
            }
        }
        (bounds[0] < bounds[2]).then_some(bounds)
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
