//! Shared scene composition: texture cache, dirty imports and drawing.

use std::collections::HashMap;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::{Color32F, Frame, ImportMem, Texture};
use smithay::utils::{Physical, Point, Rectangle, Size, Transform};
use sugarplum_models::DesktopPoint;

use crate::cursor;
use crate::ipc::{AquaWindow, IpcServer, WindowKey};

/// Height of the menubar strip in logical pixels.
pub const MENUBAR_HEIGHT: i32 = 24;

const OUTPUT_BACKGROUND: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const DESKTOP_BACKGROUND: [f32; 4] = [0.12, 0.14, 0.18, 1.0];
const MENUBAR_COLOR: [f32; 4] = [0.88, 0.90, 0.94, 1.0];

fn color(rgba: [f32; 4]) -> Color32F {
    Color32F::new(rgba[0], rgba[1], rgba[2], rgba[3])
}

/// Maps the logical desktop onto the output: integer `scale`, then `offset` in output pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub output: (i32, i32),
    pub desktop: (i32, i32),
    pub scale: i32,
    pub offset: (i32, i32),
}

impl Layout {
    /// The desktop is the whole output at scale 1 (the winit window and desktop screenshots).
    pub fn identity(size: (i32, i32)) -> Self {
        Self {
            output: size,
            desktop: size,
            scale: 1,
            offset: (0, 0),
        }
    }

    /// The largest integer scale that fits the desktop, centered in the output.
    pub fn fit(output: (i32, i32), desktop: (i32, i32)) -> Self {
        let scale = (output.0 / desktop.0.max(1))
            .min(output.1 / desktop.1.max(1))
            .max(1);
        Self {
            output,
            desktop,
            scale,
            offset: (
                (output.0 - desktop.0 * scale) / 2,
                (output.1 - desktop.1 * scale) / 2,
            ),
        }
    }

    /// Output pixel of a logical desktop point.
    pub fn point_to_output(&self, x: i32, y: i32) -> (i32, i32) {
        (
            self.offset.0 + x * self.scale,
            self.offset.1 + y * self.scale,
        )
    }

    fn desktop_rect(&self) -> Rectangle<i32, Physical> {
        Rectangle::new(
            self.offset.into(),
            (self.desktop.0 * self.scale, self.desktop.1 * self.scale).into(),
        )
    }

    fn menubar_rect(&self) -> Rectangle<i32, Physical> {
        Rectangle::new(
            self.offset.into(),
            (
                self.desktop.0 * self.scale,
                MENUBAR_HEIGHT.min(self.desktop.1) * self.scale,
            )
                .into(),
        )
    }

    fn window_rect(&self, win: &AquaWindow) -> Rectangle<i32, Physical> {
        let (x, y) = self.point_to_output(win.rect.origin.x, win.rect.origin.y);
        let size = win.rect.size;
        Rectangle::new(
            (x, y).into(),
            (
                size.width as i32 * self.scale,
                size.height as i32 * self.scale,
            )
                .into(),
        )
    }
}

/// Textures of one renderer: one per window plus the cursor.
pub struct Scene<T> {
    textures: HashMap<WindowKey, T>,
    cursor: Option<T>,
}

impl<T> Default for Scene<T> {
    fn default() -> Self {
        Self {
            textures: HashMap::new(),
            cursor: None,
        }
    }
}

impl<T> Scene<T> {
    /// Drop textures of windows that no longer exist.
    pub fn prune(&mut self, ipc: &IpcServer) {
        self.textures.retain(|key, _| ipc.windows.contains_key(key));
    }

    /// Import the shared pixels of every dirty window.
    pub fn import_dirty<R>(&mut self, renderer: &mut R, ipc: &mut IpcServer)
    where
        R: ImportMem<TextureId = T>,
    {
        self.prune(ipc);
        for win in ipc.windows.values_mut() {
            let Some(mmap) = win
                .mmap
                .as_ref()
                .filter(|_| win.dirty && !win.rect.size.is_empty())
            else {
                continue;
            };
            let size = win.rect.size;
            let expected = (size.height as usize) * (win.stride as usize);
            if mmap.len() < expected {
                continue;
            }
            match renderer.import_memory(
                &mmap[..expected],
                Fourcc::Argb8888,
                Size::from((size.width as i32, size.height as i32)),
                false,
            ) {
                Ok(tex) => {
                    self.textures.insert((win.pid, win.wid), tex);
                    win.presented = true;
                    win.dirty = false;
                }
                Err(e) => {
                    tracing::warn!(
                        "import_memory failed pid={} wid={}: {e:?}",
                        win.pid,
                        win.wid
                    );
                }
            }
        }
    }

    /// Import the arrow cursor once per renderer.
    pub fn ensure_cursor<R>(&mut self, renderer: &mut R)
    where
        R: ImportMem<TextureId = T>,
    {
        if self.cursor.is_some() {
            return;
        }
        match renderer.import_memory(
            &cursor::argb8888(),
            Fourcc::Argb8888,
            Size::from((cursor::WIDTH as i32, cursor::HEIGHT as i32)),
            false,
        ) {
            Ok(tex) => self.cursor = Some(tex),
            Err(e) => tracing::warn!("cursor import failed: {e:?}"),
        }
    }
}

/// Draw the desktop: output black, desktop background, menubar strip, windows and optionally the
/// cursor (a logical desktop point) last.
pub fn draw<F: Frame>(
    frame: &mut F,
    scene: &Scene<F::TextureId>,
    ipc: &IpcServer,
    layout: &Layout,
    cursor_at: Option<DesktopPoint>,
) -> Result<(), F::Error> {
    let full = Rectangle::<i32, Physical>::from_size(layout.output.into());
    frame.clear(color(OUTPUT_BACKGROUND), &[full])?;
    let desktop = layout.desktop_rect();
    // Damage rectangles are relative to the destination rectangle.
    frame.draw_solid(
        desktop,
        &[Rectangle::from_size(desktop.size)],
        color(DESKTOP_BACKGROUND),
    )?;

    for win in ipc.visible_windows() {
        let Some(tex) = scene.textures.get(&(win.pid, win.wid)) else {
            continue;
        };
        if win.is_menubar() {
            let strip = layout.menubar_rect();
            frame.draw_solid(
                strip,
                &[Rectangle::from_size(strip.size)],
                color(MENUBAR_COLOR),
            )?;
        }
        let size = tex.size();
        let src = Rectangle::from_size(Size::from((f64::from(size.w), f64::from(size.h))));
        let dst = layout.window_rect(win);
        let dmg = [Rectangle::<i32, Physical>::from_size(dst.size)];
        frame.render_texture_from_to(tex, src, dst, &dmg, &[], Transform::Normal, 1.0)?;
    }

    if let (Some(point), Some(tex)) = (cursor_at, scene.cursor.as_ref()) {
        let (px, py) = layout.point_to_output(point.x, point.y);
        let size = Size::<i32, Physical>::from((
            cursor::WIDTH as i32 * layout.scale,
            cursor::HEIGHT as i32 * layout.scale,
        ));
        let dst = Rectangle::new(Point::<i32, Physical>::from((px, py)), size);
        let src = Rectangle::from_size(Size::from((cursor::WIDTH as f64, cursor::HEIGHT as f64)));
        let dmg = [Rectangle::<i32, Physical>::from_size(size)];
        frame.render_texture_from_to(tex, src, dst, &dmg, &[], Transform::Normal, 1.0)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_the_vm_output() {
        let layout = Layout::fit((3420, 2148), (1280, 800));
        assert_eq!(layout.scale, 2);
        assert_eq!(layout.offset, (430, 274));
        assert_eq!(layout.point_to_output(10, 5), (450, 284));
    }

    #[test]
    fn scale_never_drops_below_one() {
        let layout = Layout::fit((1024, 600), (1280, 800));
        assert_eq!(layout.scale, 1);
        assert_eq!(layout.offset, (-128, -100));
    }

    #[test]
    fn exact_fit_has_no_letterbox() {
        let layout = Layout::fit((2560, 1600), (1280, 800));
        assert_eq!((layout.scale, layout.offset), (2, (0, 0)));
    }

    #[test]
    fn scale_is_limited_by_the_tighter_axis() {
        assert_eq!(Layout::fit((5000, 1700), (1280, 800)).scale, 2);
    }

    #[test]
    fn identity_covers_the_output() {
        let layout = Layout::identity((640, 480));
        assert_eq!(layout.scale, 1);
        assert_eq!(layout.offset, (0, 0));
        assert_eq!(layout.desktop_rect().size, (640, 480).into());
        assert_eq!(layout.menubar_rect().size, (640, 24).into());
    }

    #[test]
    fn menubar_clips_to_tiny_desktops() {
        let layout = Layout::identity((100, 10));
        assert_eq!(layout.menubar_rect().size, (100, 10).into());
    }
}
