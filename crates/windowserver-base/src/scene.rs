//! The windows: which there are, what they look like and how they are ordered.

mod appearance;
mod groups;
mod movement;
mod ordering;
mod stacking;
mod surfaces;
mod transform;
mod window;

use sugarplum_models::display::backing_size;
use sugarplum_models::{
    ConnectionId, DesktopPoint, DesktopRect, DesktopSize, DisplayConfig, HostTime, Pid, PixelScale,
    PixelSize, SurfaceId, WindowId,
};

use crate::scene::groups::OrderingGroups;
use crate::scene::movement::MovementGroups;
use crate::scene::stacking::Stacking;
use crate::scene::window::Windows;

pub use surfaces::{Surface, SurfaceContent, SurfaceState};
pub use transform::WindowTransform;
pub use window::{Window, WindowAttributes, WindowKey};

pub(crate) use window::{BackingGeneration, DEFAULT_COLOR_SPACE};

/// Every window, with its place in the stack, its ordering group and its movement group.
///
/// It knows the connection that owns a window as a number, but not whether that connection is open. What a change means for
/// clients, pixels and the screen is up to the caller.
pub(crate) struct Scene {
    windows: Windows,
    /// Has every window, and none that is gone.
    stacking: Stacking,
    groups: OrderingGroups,
    movement: MovementGroups,
    /// The number of the next surface, whichever window it is for. None is used twice, so a late request cannot reach
    /// another surface than it meant.
    next_surface: SurfaceId,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            windows: Windows::default(),
            stacking: Stacking::default(),
            groups: OrderingGroups::default(),
            movement: MovementGroups::default(),
            next_surface: SurfaceId(1),
        }
    }
}

/// What a change of a window's size or resolution did to its pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SizeChange {
    /// The frame it may have no longer fits and is forgotten: the caller unmaps its pixels. [`Scene::resize`] sets this for
    /// every new size, also of a window without a frame, and `WindowServer::resize_window` lays out the status items by it.
    pub frame_dropped: bool,
    /// Its size in pixels, if that is another one now.
    pub pixels: Option<PixelSize>,
}

impl Scene {
    /// Add a window of `owner`, a connection of the process `pid`, on top of the windows of the default level. It is not
    /// ordered in. `None` once window numbers run out.
    pub fn create(&mut self, owner: ConnectionId, pid: Pid, rect: DesktopRect) -> Option<WindowId> {
        let wid = self.windows.allocate()?;
        let key = (pid, wid);
        // The stack takes a window that is not recorded yet for one of the default level, which it will have.
        self.stacking.push(key, &self.windows);
        let win = self.windows.entry(key);
        win.owner = owner;
        win.rect = rect;
        Some(wid)
    }

    /// Remove a window. Those attached to it in its ordering group are attached to nothing from now on, and those in its
    /// movement group to its own parent there, if it has one.
    pub fn remove(&mut self, key: WindowKey) -> Option<Window> {
        let win = self.windows.remove(key)?;
        self.stacking.remove(key);
        self.groups.detach_all(key);
        self.forget_movement(key);
        Some(win)
    }

    /// Remove every window of a connection.
    pub fn remove_owned_by(&mut self, owner: ConnectionId) -> Vec<Window> {
        let removed = self.windows.remove_owned_by(owner);
        self.stacking.retain(&self.windows);
        for win in &removed {
            self.groups.detach_all(win.key());
            self.forget_movement(win.key());
        }
        removed
    }

    /// The window with this key.
    pub fn get(&self, key: WindowKey) -> Option<&Window> {
        self.windows.get(key)
    }

    /// The window with this key, to change what no other window depends on.
    pub fn get_mut(&mut self, key: WindowKey) -> Option<&mut Window> {
        self.windows.get_mut(key)
    }

    /// The window with this number, whichever process owns it.
    pub fn find(&self, wid: WindowId) -> Option<&Window> {
        self.windows.find(wid)
    }

    /// Whether there is a window with this key.
    pub fn contains(&self, key: WindowKey) -> bool {
        self.windows.contains(key)
    }

    /// Every window, by process and number.
    pub fn iter(&self) -> impl Iterator<Item = &Window> {
        self.windows.iter()
    }

    /// Every window, as [`Self::get_mut`] gives it.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Window> {
        self.windows.iter_mut()
    }

    /// Move a window. Returns its frame, or `None` if there is no such window.
    pub fn move_to(&mut self, key: WindowKey, origin: DesktopPoint) -> Option<DesktopRect> {
        let win = self.windows.get_mut(key)?;
        win.rect.origin = origin;
        Some(win.rect)
    }

    /// Give a window another size where it is. Its frame does not fit a new size. `None` if there is no such window.
    pub fn resize(&mut self, key: WindowKey, size: DesktopSize) -> Option<SizeChange> {
        let win = self.windows.get_mut(key)?;
        let before = win.pixel_size();
        let frame_dropped = win.rect.size != size;
        if frame_dropped {
            win.backing_size = PixelSize::default();
        }
        win.rect.size = size;
        Some(SizeChange {
            frame_dropped,
            pixels: win.pixel_size_if_not(before),
        })
    }

    /// Set the resolution a window's app draws it at. A frame that has the right size on `display` already stays. Nothing
    /// changes for a resolution that is no positive number. `None` if there is no such window.
    pub fn set_resolution(
        &mut self,
        key: WindowKey,
        to: PixelScale,
        display: DisplayConfig,
    ) -> Option<SizeChange> {
        let win = self.windows.get_mut(key)?;
        let usable = to.get().is_finite() && to.get() > 0.0;
        if !usable || (win.resolution.get() - to.get()).abs() <= f64::EPSILON {
            return Some(SizeChange::default());
        }
        let before = win.pixel_size();
        win.resolution = to;
        // A late resolution notification can describe the already
        // presented Dock. Its observer skips identical frames.
        let fitting = backing_size(win.rect.size, display.window_scale(to));
        let frame_dropped = win.backing_size != fitting;
        if frame_dropped {
            win.backing_size = PixelSize::default();
        }
        Some(SizeChange {
            frame_dropped,
            pixels: win.pixel_size_if_not(before),
        })
    }

    /// The windows on screen, bottom first: those below the Dock's level, the Dock, then everything
    /// above its level. The server's menu bar is drawn and takes presses between the last two.
    pub fn visible(&self) -> impl DoubleEndedIterator<Item = &Window> {
        self.stacking.visible(&self.windows)
    }

    /// The windows to draw below the menu bar, bottom first, with those fading out: those below the
    /// Dock's level, then the Dock.
    pub fn drawn_below_menu_bar(&self) -> impl DoubleEndedIterator<Item = &Window> {
        self.stacking.drawn_below_menu_bar(&self.windows)
    }

    /// The windows to draw above the menu bar, bottom first, with those fading out: those above the
    /// Dock's level.
    pub fn drawn_above_menu_bar(&self) -> impl DoubleEndedIterator<Item = &Window> {
        self.stacking.drawn_above_menu_bar(&self.windows)
    }

    /// Every window, front to back, with its tier ([`Stacking::listing`]).
    pub fn listing(&self) -> Vec<(&Window, &'static str)> {
        self.stacking.listing(&self.windows)
    }

    /// Every window, on screen or not, front to back ([`Stacking::front_to_back`]).
    pub fn front_to_back(&self) -> Vec<&Window> {
        self.stacking.front_to_back(&self.windows)
    }

    /// Whether a window's opacity is changing.
    pub fn fading(&self) -> bool {
        self.windows.iter().any(Window::has_fade)
    }

    /// Move the fades to `now`, which is when one starts that began since the last call. Returns whether anything changed.
    pub fn tick(&mut self, now: HostTime) -> bool {
        let mut changed = false;
        for win in self.windows.iter_mut() {
            if win.has_fade() {
                changed = true;
                if win.advance_fade(now) {
                    tracing::debug!(pid = win.pid().0, wid = win.wid().0, "fade ended");
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{
        DisplayScale, GroupOrdering, OrderPlace, RefreshRate, Stride, WindowLevel,
    };

    use super::*;

    pub(super) const OWNER: ConnectionId = ConnectionId(1);
    const PID: Pid = Pid(10);

    /// Add a window of 50 by 40 points that is on screen: ordered in, with a frame of its size.
    pub(super) fn shown(scene: &mut Scene, owner: ConnectionId) -> WindowKey {
        let wid = scene.create(owner, PID, DesktopRect::new(0, 0, 50, 40));
        let key = (PID, wid.expect("created"));
        assert!(scene.order(key, OrderPlace::Above, WindowId::NONE));
        let win = scene.get_mut(key).expect("a window");
        win.take_frame(PixelSize::new(50, 40), Stride::packed(50));
        win.presented = true;
        key
    }

    /// The windows on screen, bottom first.
    pub(super) fn stack(scene: &Scene) -> Vec<WindowKey> {
        scene.visible().map(Window::key).collect()
    }

    #[test]
    fn a_window_that_goes_leaves_the_stack_and_its_group() {
        let mut scene = Scene::default();
        let [parent, middle, child] = [(); 3].map(|()| shown(&mut scene, OWNER));
        assert!(scene.attach(parent, middle, GroupOrdering::Above));
        assert!(scene.attach(middle, child, GroupOrdering::Above));
        let gone = scene.remove(middle).expect("a window");
        assert_eq!(gone.key(), middle);
        assert!(scene.get(middle).is_none() && scene.find(middle.1).is_none());
        assert_eq!(scene.stacking.highest(&[middle]), None);
        assert_eq!(stack(&scene), [parent, child]);
        // Neither of its neighbours is attached to anything, or to each other.
        assert_eq!(scene.group(parent), [parent]);
        assert_eq!(scene.group(child), [child]);
        assert!(scene.remove(middle).is_none(), "it is gone already");
        assert_eq!(stack(&scene), [parent, child]);
    }

    #[test]
    fn the_windows_of_a_connection_go_together_and_others_stay() {
        let mut scene = Scene::default();
        let first = shown(&mut scene, OWNER);
        let other = shown(&mut scene, ConnectionId(2));
        let second = shown(&mut scene, OWNER);
        assert!(scene.attach(first, second, GroupOrdering::Above));
        let gone = scene.remove_owned_by(OWNER);
        let gone: Vec<WindowKey> = gone.iter().map(Window::key).collect();
        assert_eq!(gone, [first, second]);
        assert_eq!(scene.iter().map(Window::key).collect::<Vec<_>>(), [other]);
        assert_eq!(scene.stacking.highest(&[first, second]), None);
        assert_eq!(stack(&scene), [other]);
        assert_eq!(scene.group(first), [first]);
    }

    /// A number that is used again would let a late request reach another window.
    #[test]
    fn a_window_number_is_not_used_again() {
        let mut scene = Scene::default();
        let first = shown(&mut scene, OWNER);
        assert!(scene.remove(first).is_some());
        assert_ne!(shown(&mut scene, OWNER), first);
    }

    #[test]
    fn a_new_window_goes_below_those_of_a_higher_level() {
        let mut scene = Scene::default();
        let [normal, floating] = [(); 2].map(|()| shown(&mut scene, OWNER));
        scene.set_own_level(floating, WindowLevel::Floating);
        let new = shown(&mut scene, OWNER);
        assert_eq!(stack(&scene), [normal, new, floating]);
    }

    #[test]
    fn a_new_size_drops_the_frame_and_the_same_size_does_not() {
        let mut scene = Scene::default();
        let key = shown(&mut scene, OWNER);
        let same = scene.resize(key, DesktopSize::new(50, 40));
        assert_eq!(same, Some(SizeChange::default()));
        assert_eq!(
            scene.get(key).unwrap().backing_size(),
            PixelSize::new(50, 40)
        );
        let other = scene.resize(key, DesktopSize::new(60, 40));
        let expected = SizeChange {
            frame_dropped: true,
            pixels: Some(PixelSize::new(60, 40)),
        };
        assert_eq!(other, Some(expected));
        let win = scene.get(key).unwrap();
        assert_eq!(win.rect(), DesktopRect::new(0, 0, 60, 40));
        assert!(win.backing_size().is_empty());
        let none = (PID, WindowId(1));
        assert_eq!(scene.resize(none, DesktopSize::new(1, 1)), None);
    }

    #[test]
    fn a_new_resolution_keeps_a_frame_that_has_its_size_already() {
        // At a scale of 2 a window is shown with twice its size in pixels.
        let display = DisplayConfig {
            size: DesktopSize::new(640, 480),
            refresh: RefreshRate(60),
            scale: DisplayScale::new(2),
        };
        let mut scene = Scene::default();
        let key = shown(&mut scene, OWNER);
        let mut set = |to: f64| scene.set_resolution(key, PixelScale::new(to), display);
        let unchanged = Some(SizeChange::default());
        // The one it has, and those no window can have.
        for resolution in [1.0, 0.0, -2.0, f64::NAN, f64::INFINITY] {
            assert_eq!(set(resolution), unchanged, "{resolution}");
        }
        let pixels = Some(PixelSize::new(100, 80));
        let dropped = SizeChange {
            frame_dropped: true,
            pixels,
        };
        assert_eq!(set(2.0), Some(dropped));
        assert_eq!(set(2.0), unchanged);

        let mut scene = Scene::default();
        let key = shown(&mut scene, OWNER);
        let win = scene.get_mut(key).unwrap();
        win.take_frame(PixelSize::new(100, 80), Stride::packed(100));
        let kept = SizeChange {
            frame_dropped: false,
            pixels,
        };
        let change = scene.set_resolution(key, PixelScale::new(2.0), display);
        assert_eq!(change, Some(kept));
        assert_eq!(
            scene.get(key).unwrap().backing_size(),
            PixelSize::new(100, 80)
        );
    }
}
