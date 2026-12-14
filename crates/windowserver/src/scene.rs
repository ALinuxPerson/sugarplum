//! Shared scene composition: texture cache, dirty imports and drawing.

use std::collections::HashMap;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::{Color32F, Frame, ImportMem, Texture};
use smithay::utils::{Physical, Point, Rectangle, Size, Transform};
use sugarplum_models::{DesktopPoint, DesktopSize, DesktopVector};
use sugarplum_windowserver_base::{Backings, Window, WindowKey, WindowServer};

use crate::cursor;

/// Height of the menubar strip in logical pixels.
pub const MENUBAR_HEIGHT: u32 = 24;

const OUTPUT_BACKGROUND: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const DESKTOP_BACKGROUND: [f32; 4] = [0.12, 0.14, 0.18, 1.0];
const MENUBAR_COLOR: [f32; 4] = [0.88, 0.90, 0.94, 1.0];

const fn color(rgba: [f32; 4]) -> Color32F {
    Color32F::new(rgba[0], rgba[1], rgba[2], rgba[3])
}

/// Maps the logical desktop onto the output: integer `scale`, then `offset` in output pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub output: Size<i32, Physical>,
    pub desktop: DesktopSize,
    pub scale: i32,
    pub offset: Point<i32, Physical>,
}

impl Layout {
    /// The desktop is the whole output at scale 1 (the winit window and desktop screenshots).
    pub fn identity(size: Size<i32, Physical>) -> Self {
        Self {
            output: size,
            desktop: DesktopSize::new(size.w.max(0) as u32, size.h.max(0) as u32),
            scale: 1,
            offset: Point::from((0, 0)),
        }
    }

    /// The largest integer scale that fits the desktop, centered in the output.
    pub fn fit(output: Size<i32, Physical>, desktop: DesktopSize) -> Self {
        let size = desktop.to_i32();
        let scale = (output.w / size.width.max(1))
            .min(output.h / size.height.max(1))
            .max(1);
        Self {
            output,
            desktop,
            scale,
            offset: Point::from((
                (output.w - size.width * scale) / 2,
                (output.h - size.height * scale) / 2,
            )),
        }
    }

    /// Output pixel of a logical desktop point.
    pub fn point_to_output(&self, point: DesktopPoint) -> Point<i32, Physical> {
        Point::from((
            self.offset.x + point.x * self.scale,
            self.offset.y + point.y * self.scale,
        ))
    }

    /// The desktop point under an output pixel, clamped to the desktop.
    pub fn output_to_desktop(&self, pixel: Point<f64, Physical>) -> DesktopPoint {
        let scale = f64::from(self.scale);
        let axis = |pixel: f64, offset: i32, extent: u32| {
            (((pixel - f64::from(offset)) / scale).floor() as i32).clamp(0, extent as i32 - 1)
        };
        DesktopPoint::new(
            axis(pixel.x, self.offset.x, self.desktop.width),
            axis(pixel.y, self.offset.y, self.desktop.height),
        )
    }

    /// How far across the desktop a pointer movement in output pixels goes.
    pub fn delta_to_desktop(&self, x: f64, y: f64) -> DesktopVector {
        let scale = f64::from(self.scale.max(1));
        DesktopVector::new(x / scale, y / scale)
    }

    fn scaled(&self, width: u32, height: u32) -> Size<i32, Physical> {
        Size::from((width as i32 * self.scale, height as i32 * self.scale))
    }

    fn desktop_rect(&self) -> Rectangle<i32, Physical> {
        Rectangle::new(
            self.offset,
            self.scaled(self.desktop.width, self.desktop.height),
        )
    }

    fn menubar_rect(&self) -> Rectangle<i32, Physical> {
        let height = MENUBAR_HEIGHT.min(self.desktop.height);
        Rectangle::new(self.offset, self.scaled(self.desktop.width, height))
    }

    fn window_rect(&self, win: &Window) -> Rectangle<i32, Physical> {
        let rect = win.rect();
        Rectangle::new(
            self.point_to_output(rect.origin),
            self.scaled(rect.size.width, rect.size.height),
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
    pub fn prune<B: Backings>(&mut self, server: &WindowServer<B>) {
        self.textures.retain(|&key, _| server.window(key).is_some());
    }

    /// Import the shared pixels of every dirty window.
    pub fn import_dirty<R, B>(&mut self, renderer: &mut R, server: &mut WindowServer<B>)
    where
        R: ImportMem<TextureId = T>,
        B: Backings,
    {
        self.prune(server);
        let dirty: Vec<WindowKey> = server.dirty_windows().map(Window::key).collect();
        for key in dirty {
            let (Some(win), Some(pixels)) = (server.window(key), server.backings().pixels(key))
            else {
                continue;
            };
            let size = win.rect().size;
            let expected = (size.height as usize) * (win.stride() as usize);
            if pixels.len() < expected {
                continue;
            }
            match renderer.import_memory(
                &pixels[..expected],
                Fourcc::Argb8888,
                Size::from((size.width as i32, size.height as i32)),
                false,
            ) {
                Ok(tex) => {
                    self.textures.insert(key, tex);
                    server.mark_presented(key);
                }
                Err(e) => {
                    tracing::warn!("import_memory failed pid={} wid={}: {e:?}", key.0, key.1);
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
pub fn draw<F: Frame, B: Backings>(
    frame: &mut F,
    scene: &Scene<F::TextureId>,
    server: &WindowServer<B>,
    layout: &Layout,
    cursor_at: Option<DesktopPoint>,
) -> Result<(), F::Error> {
    let full = Rectangle::<i32, Physical>::from_size(layout.output);
    frame.clear(color(OUTPUT_BACKGROUND), &[full])?;
    let desktop = layout.desktop_rect();
    // Damage rectangles are relative to the destination rectangle.
    frame.draw_solid(
        desktop,
        &[Rectangle::from_size(desktop.size)],
        color(DESKTOP_BACKGROUND),
    )?;

    for win in server.visible_windows() {
        let Some(tex) = scene.textures.get(&win.key()) else {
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
        let size = Size::<i32, Physical>::from((
            cursor::WIDTH as i32 * layout.scale,
            cursor::HEIGHT as i32 * layout.scale,
        ));
        let dst = Rectangle::new(layout.point_to_output(point), size);
        let src = Rectangle::from_size(Size::from((cursor::WIDTH as f64, cursor::HEIGHT as f64)));
        let dmg = [Rectangle::<i32, Physical>::from_size(size)];
        frame.render_texture_from_to(tex, src, dst, &dmg, &[], Transform::Normal, 1.0)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESKTOP: DesktopSize = DesktopSize::new(1280, 800);

    fn vm() -> Layout {
        Layout::fit(Size::from((3420, 2148)), DESKTOP)
    }

    #[test]
    fn fits_the_vm_output() {
        let layout = vm();
        assert_eq!(layout.scale, 2);
        assert_eq!(layout.offset, Point::from((430, 274)));
        assert_eq!(
            layout.point_to_output(DesktopPoint::new(10, 5)),
            Point::from((450, 284))
        );
    }

    #[test]
    fn scale_never_drops_below_one() {
        let layout = Layout::fit(Size::from((1024, 600)), DESKTOP);
        assert_eq!(layout.scale, 1);
        assert_eq!(layout.offset, Point::from((-128, -100)));
    }

    #[test]
    fn exact_fit_has_no_letterbox() {
        let layout = Layout::fit(Size::from((2560, 1600)), DESKTOP);
        assert_eq!((layout.scale, layout.offset), (2, Point::from((0, 0))));
    }

    #[test]
    fn scale_is_limited_by_the_tighter_axis() {
        assert_eq!(Layout::fit(Size::from((5000, 1700)), DESKTOP).scale, 2);
    }

    #[test]
    fn identity_covers_the_output() {
        let layout = Layout::identity(Size::from((640, 480)));
        assert_eq!(layout.scale, 1);
        assert_eq!(layout.offset, Point::from((0, 0)));
        assert_eq!(layout.desktop_rect().size, Size::from((640, 480)));
        assert_eq!(layout.menubar_rect().size, Size::from((640, 24)));
    }

    #[test]
    fn menubar_clips_to_tiny_desktops() {
        let layout = Layout::identity(Size::from((100, 10)));
        assert_eq!(layout.menubar_rect().size, Size::from((100, 10)));
    }

    #[test]
    fn absolute_positions_map_through_offset_and_scale() {
        for (pixel, point) in [
            ((430.0, 274.0), (0, 0)),
            ((450.0, 284.0), (10, 5)),
            ((1710.0, 1074.0), (640, 400)),
        ] {
            assert_eq!(vm().output_to_desktop(pixel.into()), point.into());
        }
    }

    #[test]
    fn absolute_positions_clamp_into_the_letterbox() {
        let layout = vm();
        assert_eq!(
            layout.output_to_desktop((0.0, 0.0).into()),
            DesktopPoint::new(0, 0)
        );
        assert_eq!(
            layout.output_to_desktop((3419.0, 2147.0).into()),
            DesktopPoint::new(1279, 799)
        );
    }

    #[test]
    fn uinput_samples_land_inside_the_desktop() {
        // The helper samples at 40% and 60% of the absolute range.
        for fraction in [0.4, 0.6] {
            let pixel = (3420.0 * fraction, 2148.0 * fraction);
            let point = vm().output_to_desktop(pixel.into());
            assert!(
                (1..1279).contains(&point.x) && (1..799).contains(&point.y),
                "{point:?}"
            );
        }
    }

    #[test]
    fn relative_motion_divides_by_scale() {
        assert_eq!(
            vm().delta_to_desktop(4.0, -6.0),
            DesktopVector::new(2.0, -3.0)
        );
    }
}
