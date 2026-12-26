//! Shared scene composition: texture cache, dirty imports and drawing.

use std::time::Instant;

use euclid::Rect;
use rustc_hash::FxHashMap;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::{Color32F, Frame, ImportMem, Texture, TextureFilter};
use smithay::utils::{Buffer, Physical, Point, Rectangle, Size, Transform};
use sugarplum_models::paths;
use sugarplum_models::{
    Desktop, DesktopPoint, DesktopRect, DesktopSize, DesktopVector, DisplayScale, MenuBarRect,
    PixelSize,
};
use sugarplum_windowserver_base::mach::MachWindowServer;
use sugarplum_windowserver_base::{Backings, Window, WindowKey, WindowServer};

use crate::cursor;

/// Preferred backing pixel scale (`2` on HiDPI outputs above `1.0`, else `1`).
pub fn backing_scale(output_scale: f64) -> DisplayScale {
    DisplayScale::new(if output_scale.is_finite() && output_scale > 1.0 {
        2
    } else {
        1
    })
}

const OUTPUT_BACKGROUND: Color32F = Color32F::BLACK;
const DESKTOP_BACKGROUND: Color32F = Color32F::new(0.12, 0.14, 0.18, 1.0);
const MENUBAR_COLOR: Color32F = Color32F::new(0.88, 0.90, 0.94, 1.0);
/// The pill behind the highlighted title is the bar colour times 192/218: Big Sur in software
/// rendering drew it gray (192, 192, 192) on a (218, 218, 218) bar. The tint the app sends is not
/// used yet.
const PILL_RATIO: f32 = 192.0 / 218.0;
/// The pill's rows in points from the top of the bar as `(first, end, inset)`: a rounded rectangle of
/// about 3 points radius, measured from a Big Sur capture. Each row is cut `inset` points at both
/// ends.
const PILL_ROWS: [(u32, u32, i32); 5] =
    [(0, 1, 3), (1, 3, 1), (3, 21, 0), (21, 23, 1), (23, 24, 3)];

/// [`MENUBAR_COLOR`] times [`PILL_RATIO`], as opaque as the bar.
fn pill_color() -> Color32F {
    let [r, g, b, a] = MENUBAR_COLOR.components();
    Color32F::new(r * PILL_RATIO, g * PILL_RATIO, b * PILL_RATIO, a)
}

/// A size in backing pixels as smithay's output size.
pub fn physical_size(size: PixelSize) -> Size<i32, Physical> {
    Size::from((size.width as i32, size.height as i32))
}

/// A size in backing pixels as smithay's texture size.
pub fn buffer_size(size: PixelSize) -> Size<i32, Buffer> {
    Size::from((size.width as i32, size.height as i32))
}

/// Maps the logical desktop onto the output: `scale`, then `offset` in output pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub output: Size<i32, Physical>,
    pub desktop: DesktopSize,
    pub scale: f64,
    pub offset: Point<i32, Physical>,
}

impl Layout {
    /// The largest integer scale that fits the desktop, centered in the output.
    pub fn fit(output: Size<i32, Physical>, desktop: DesktopSize) -> Self {
        let size = desktop.to_i32();
        let scale = (output.w / size.width.max(1))
            .min(output.h / size.height.max(1))
            .max(1);
        Self {
            output,
            desktop,
            scale: f64::from(scale),
            offset: Point::from((
                (output.w - size.width * scale) / 2,
                (output.h - size.height * scale) / 2,
            )),
        }
    }

    /// Scale the desktop by `scale` (capped so the desktop fits inside `output`), centered in `output`.
    pub fn at_scale(output: Size<i32, Physical>, desktop: DesktopSize, scale: f64) -> Self {
        let host_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let scale = if output.w > 0 && output.h > 0 {
            let sx = f64::from(output.w) / f64::from(desktop.width.max(1));
            let sy = f64::from(output.h) / f64::from(desktop.height.max(1));
            host_scale.min(sx.min(sy))
        } else {
            host_scale
        };
        let scaled_w = (f64::from(desktop.width) * scale).round() as i32;
        let scaled_h = (f64::from(desktop.height) * scale).round() as i32;
        Self {
            output,
            desktop,
            scale,
            offset: Point::from(((output.w - scaled_w) / 2, (output.h - scaled_h) / 2)),
        }
    }

    /// The black margins are outside the desktop, even though drag motion
    /// there is clamped to the closest desktop edge.
    pub fn contains(&self, pixel: Point<f64, Physical>) -> bool {
        self.desktop_rect().to_f64().contains(pixel)
    }

    /// Output pixel of a logical desktop point.
    pub fn point_to_output(&self, point: DesktopPoint) -> Point<i32, Physical> {
        Point::from((
            self.offset.x + (f64::from(point.x) * self.scale).round() as i32,
            self.offset.y + (f64::from(point.y) * self.scale).round() as i32,
        ))
    }

    /// The desktop point under an output pixel, clamped to the desktop.
    pub fn output_to_desktop(&self, pixel: Point<f64, Physical>) -> DesktopPoint {
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        let axis = |pixel: f64, offset: i32, extent: u32| {
            let max = extent.saturating_sub(1) as i32;
            (((pixel - f64::from(offset)) / scale).floor() as i32).clamp(0, max)
        };
        DesktopPoint::new(
            axis(pixel.x, self.offset.x, self.desktop.width),
            axis(pixel.y, self.offset.y, self.desktop.height),
        )
    }

    /// How far across the desktop a pointer movement in output pixels goes.
    pub fn delta_to_desktop(&self, x: f64, y: f64) -> DesktopVector {
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        DesktopVector::new(x / scale, y / scale)
    }

    /// The output pixels from `start` over `extent` points: at least one, unless the extent is 0.
    fn span_to_output(&self, start: f64, extent: f64, offset: i32) -> (i32, i32) {
        /// No edge is further from the output's corner than this, because the renderer adds edges and sizes as `i32`. A window's
        /// transforms can scale it to any size.
        const FARTHEST: f64 = 16_777_216.0;
        let edge = |point: f64| {
            let pixel = f64::from(offset) + (point * self.scale).round();
            pixel.clamp(-FARTHEST, FARTHEST) as i32
        };
        let lo = edge(start);
        if extent == 0.0 {
            return (lo, 0);
        }
        (lo, (edge(start + extent) - lo).max(1))
    }

    fn scaled(&self, width: u32, height: u32) -> Size<i32, Physical> {
        let axis = |extent: u32| {
            if extent == 0 {
                0
            } else {
                ((f64::from(extent) * self.scale).round() as i32).max(1)
            }
        };
        Size::from((axis(width), axis(height)))
    }

    fn desktop_rect(&self) -> Rectangle<i32, Physical> {
        let (x, w) = self.span_to_output(0.0, self.desktop.width.into(), self.offset.x);
        let (y, h) = self.span_to_output(0.0, self.desktop.height.into(), self.offset.y);
        Rectangle::new(Point::from((x, y)), Size::from((w, h)))
    }

    fn rect_to_output(&self, rect: DesktopRect) -> Rectangle<i32, Physical> {
        self.picture_to_output(rect.to_f64())
    }

    fn picture_to_output(&self, rect: Rect<f64, Desktop>) -> Rectangle<i32, Physical> {
        let (x, w) = self.span_to_output(rect.origin.x, rect.size.width, self.offset.x);
        let (y, h) = self.span_to_output(rect.origin.y, rect.size.height, self.offset.y);
        Rectangle::new(Point::from((x, y)), Size::from((w, h)))
    }

    /// Where a window is drawn, which its transforms decide.
    fn window_rect(&self, win: &Window) -> Rectangle<i32, Physical> {
        self.picture_to_output(win.picture())
    }

    /// The menu bar's image window and where it is drawn: on the bar, at the window's own size.
    fn bar_image<'a, B: Backings>(
        &self,
        server: &'a WindowServer<B>,
    ) -> Option<(&'a Window, Rectangle<i32, Physical>)> {
        let view = server.menu_bar();
        let win = server.window(view.image?)?;
        let at_bar = DesktopRect {
            origin: view.rect.origin,
            size: win.rect().size,
        };
        Some((win, self.rect_to_output(at_bar)))
    }
}

const fn fractional_upscale(src: i32, dst: i32) -> bool {
    src > 0 && dst > src && dst % src != 0
}

impl<T: Texture> Scene<T> {
    /// GLES selects one magnification filter per frame. Use nearest only
    /// when all magnified textures land on whole pixel multiples.
    pub fn filter<B: Backings>(&self, server: &WindowServer<B>, layout: &Layout) -> TextureFilter {
        let bar = layout.bar_image(server);
        let drawn = server
            .drawn_windows()
            .map(|win| (win, layout.window_rect(win)))
            .chain(bar);
        for (win, dst) in drawn {
            let Some(tex) = self.textures.get(&win.key()) else {
                continue;
            };
            let src = tex.size();
            if fractional_upscale(src.w, dst.size.w) || fractional_upscale(src.h, dst.size.h) {
                return TextureFilter::Linear;
            }
        }
        TextureFilter::Nearest
    }
}

/// Textures of one renderer: one per window plus the cursor.
pub struct Scene<T> {
    textures: FxHashMap<WindowKey, T>,
    cursor: Option<T>,
}

impl<T> Default for Scene<T> {
    fn default() -> Self {
        Self {
            textures: FxHashMap::default(),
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
    pub fn import_dirty<R, B>(&mut self, renderer: &mut R, server: &mut MachWindowServer<B>)
    where
        R: ImportMem<TextureId = T>,
        B: Backings,
    {
        self.prune(server.server());
        let dirty: Vec<WindowKey> = server.server().dirty_windows().map(Window::key).collect();
        for key in dirty {
            let session = server.server();
            let (Some(win), Some(pixels)) = (session.window(key), session.backings().pixels(key))
            else {
                tracing::debug!(
                    pid = %key.0,
                    wid = %key.1,
                    "dirty window not imported: its backing is not mapped ({})",
                    paths::backing(key.0, key.1).into_path_buf().display()
                );
                continue;
            };
            let size = win.backing_size();
            let Some(bitmap) = win.bitmap(pixels) else {
                tracing::debug!(
                    pid = %key.0,
                    wid = %key.1,
                    file_bytes = pixels.len(),
                    width = size.width,
                    height = size.height,
                    stride = %win.stride(),
                    "dirty window not imported: the backing is shorter than the frame"
                );
                continue;
            };
            // GLES import_memory has no stride argument.
            let data = bitmap.packed();
            let started = Instant::now();
            match renderer.import_memory(&data, Fourcc::Argb8888, buffer_size(size), false) {
                Ok(tex) => {
                    tracing::debug!(
                        pid = %key.0,
                        wid = %key.1,
                        width = size.width,
                        height = size.height,
                        upload_us = started.elapsed().as_micros() as u64,
                        "texture upload"
                    );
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

/// The rectangles of the pill behind a highlighted title, in output pixels: the highlight's own
/// span of the bar, with its corners cut. Empty if the span is not on the bar.
fn pill_spans(
    layout: &Layout,
    bar: DesktopRect,
    highlight: MenuBarRect,
) -> Vec<Rectangle<i32, Physical>> {
    let left_edge = i64::from(bar.origin.x);
    let right_edge = left_edge + i64::from(bar.size.width);
    let clamp = |x: f32| (x.round() as i64).clamp(left_edge, right_edge) as i32;
    let (left, right) = (clamp(highlight.x), clamp(highlight.x + highlight.width));
    PILL_ROWS
        .iter()
        .filter_map(|&(first, end, inset)| {
            let (first, end) = (first.min(bar.size.height), end.min(bar.size.height));
            let (left, right) = (left + inset, right - inset);
            (first < end && left < right).then(|| {
                let rows = DesktopRect::new(
                    left,
                    bar.origin.y + first as i32,
                    (right - left) as u32,
                    end - first,
                );
                layout.rect_to_output(rows)
            })
        })
        .collect()
}

/// Draw the menu bar from what its owner said: the strip across the desktop, the pill behind the
/// highlighted title and the app's image window of titles over both.
fn draw_menu_bar<F: Frame, B: Backings>(
    frame: &mut F,
    scene: &Scene<F::TextureId>,
    server: &WindowServer<B>,
    layout: &Layout,
) -> Result<(), F::Error> {
    let view = server.menu_bar();
    let strip = layout.rect_to_output(view.rect);
    frame.draw_solid(strip, &[Rectangle::from_size(strip.size)], MENUBAR_COLOR)?;
    if let Some(highlight) = view.highlight {
        for span in pill_spans(layout, view.rect, highlight) {
            frame.draw_solid(span, &[Rectangle::from_size(span.size)], pill_color())?;
        }
    }
    if let Some((win, dst)) = layout.bar_image(server)
        && let Some(tex) = scene.textures.get(&win.key())
    {
        draw_texture(frame, tex, dst, win.alpha())?;
    }
    Ok(())
}

fn draw_texture<F: Frame>(
    frame: &mut F,
    tex: &F::TextureId,
    dst: Rectangle<i32, Physical>,
    alpha: f32,
) -> Result<(), F::Error> {
    let size = tex.size();
    let src = Rectangle::from_size(Size::from((f64::from(size.w), f64::from(size.h))));
    let dmg = [Rectangle::<i32, Physical>::from_size(dst.size)];
    frame.render_texture_from_to(tex, src, dst, &dmg, &[], Transform::Normal, alpha)
}

fn draw_windows<'a, F: Frame>(
    frame: &mut F,
    scene: &Scene<F::TextureId>,
    layout: &Layout,
    windows: impl Iterator<Item = &'a Window>,
) -> Result<(), F::Error> {
    for win in windows {
        if let Some(tex) = scene.textures.get(&win.key()) {
            draw_texture(frame, tex, layout.window_rect(win), win.alpha())?;
        }
    }
    Ok(())
}

/// Draw the desktop: output black, desktop background, the windows up to the Dock, the menu bar,
/// the windows above the Dock's level and optionally the cursor (a logical desktop point) last.
pub fn draw<F: Frame, B: Backings>(
    frame: &mut F,
    scene: &Scene<F::TextureId>,
    server: &WindowServer<B>,
    layout: &Layout,
    cursor_at: Option<DesktopPoint>,
) -> Result<(), F::Error> {
    let full = Rectangle::<i32, Physical>::from_size(layout.output);
    frame.clear(OUTPUT_BACKGROUND, &[full])?;
    let desktop = layout.desktop_rect();
    // Damage rectangles are relative to the destination rectangle.
    frame.draw_solid(
        desktop,
        &[Rectangle::from_size(desktop.size)],
        DESKTOP_BACKGROUND,
    )?;

    draw_windows(frame, scene, layout, server.drawn_below_menu_bar())?;
    draw_menu_bar(frame, scene, server, layout)?;
    draw_windows(frame, scene, layout, server.drawn_above_menu_bar())?;

    if let (Some(point), Some(tex)) = (cursor_at, scene.cursor.as_ref()) {
        let size = layout.scaled(cursor::WIDTH as u32, cursor::HEIGHT as u32);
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
        assert_eq!(layout.scale, 2.0);
        assert_eq!(layout.offset, Point::from((430, 274)));
        assert_eq!(
            layout.point_to_output(DesktopPoint::new(10, 5)),
            Point::from((450, 284))
        );
    }

    #[test]
    fn scale_never_drops_below_one() {
        let layout = Layout::fit(Size::from((1024, 600)), DESKTOP);
        assert_eq!(layout.scale, 1.0);
        assert_eq!(layout.offset, Point::from((-128, -100)));
    }

    #[test]
    fn exact_fit_has_no_letterbox() {
        let layout = Layout::fit(Size::from((2560, 1600)), DESKTOP);
        assert_eq!((layout.scale, layout.offset), (2.0, Point::from((0, 0))));
    }

    #[test]
    fn scale_is_limited_by_the_tighter_axis() {
        assert_eq!(Layout::fit(Size::from((5000, 1700)), DESKTOP).scale, 2.0);
    }

    #[test]
    fn exact_fit_covers_the_output() {
        let layout = Layout::at_scale(Size::from((640, 480)), DesktopSize::new(640, 480), 1.0);
        assert_eq!(layout.scale, 1.0);
        assert_eq!(layout.offset, Point::from((0, 0)));
        assert_eq!(layout.desktop_rect().size, Size::from((640, 480)));
        let bar = DesktopRect::new(0, 0, 640, 24);
        assert_eq!(layout.rect_to_output(bar).size, Size::from((640, 24)));
    }

    #[test]
    fn a_picture_of_any_size_has_at_least_a_pixel_and_fits_the_renderers_numbers() {
        let layout = Layout::at_scale(Size::from((2560, 1600)), DESKTOP, 2.0);
        let picture = |x, y, w, h| {
            let points = Rect::new(euclid::point2(x, y), euclid::size2(w, h));
            layout.picture_to_output(points)
        };
        // TextEdit's window half way through a step, and at the start of its opening animation.
        assert_eq!(picture(100.25, 50.5, 10.0, 4.0), rect(201, 101, 20, 8));
        assert_eq!(
            picture(410.707, 291.762, 0.586, 0.476),
            rect(821, 584, 2, 1)
        );
        assert_eq!(picture(5.0, 5.0, 1e-9, 1e-9), rect(10, 10, 1, 1));
        // An app can scale its window to any size. Its far edge can still be computed.
        let huge = picture(-1e30, 1e30, 2e30, 1e30);
        assert!(huge.size.w > 0 && huge.size.h > 0);
        assert!(huge.loc.x.checked_add(huge.size.w).is_some());
        assert!(huge.loc.y.checked_add(huge.size.h).is_some());
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new(Point::from((x, y)), Size::from((w, h)))
    }

    #[test]
    fn a_window_off_screen_or_with_no_extent_is_drawn_where_it_is() {
        let layout = Layout::at_scale(Size::from((2560, 1600)), DESKTOP, 2.0);
        for (window, drawn) in [
            (DesktopRect::new(-30, 790, 50, 40), rect(-60, 1580, 100, 80)),
            (DesktopRect::new(300, 300, 1, 1), rect(600, 600, 2, 2)),
            (DesktopRect::new(300, 300, 0, 0), rect(600, 600, 0, 0)),
        ] {
            assert_eq!(layout.rect_to_output(window), drawn);
        }
    }

    const BAR: DesktopRect = DesktopRect::new(0, 0, 1280, 24);

    fn title(x: f32, width: f32) -> MenuBarRect {
        MenuBarRect {
            x,
            y: 0.0,
            width,
            height: 24.0,
        }
    }

    #[test]
    fn the_pill_cuts_its_corners_like_macos() {
        let layout = Layout::at_scale(Size::from((1280, 800)), DESKTOP, 1.0);
        assert_eq!(
            pill_spans(&layout, BAR, title(130.0, 50.0)),
            vec![
                rect(133, 0, 44, 1),
                rect(131, 1, 48, 2),
                rect(130, 3, 50, 18),
                rect(131, 21, 48, 2),
                rect(133, 23, 44, 1),
            ]
        );
    }

    #[test]
    fn the_pill_scales_with_the_output() {
        let layout = Layout::at_scale(Size::from((2560, 1600)), DESKTOP, 2.0);
        let spans = pill_spans(&layout, BAR, title(130.5, 50.0));
        // The edges round to whole points first: 131 to 181.
        assert_eq!(spans[0], rect(268, 0, 88, 2));
        assert_eq!(spans[2], rect(262, 6, 100, 36));
        assert_eq!(spans[4], rect(268, 46, 88, 2));
        assert_eq!(spans.iter().map(|span| span.size.h).sum::<i32>(), 48);
    }

    #[test]
    fn the_pill_stays_on_the_bar() {
        let layout = Layout::at_scale(Size::from((1280, 800)), DESKTOP, 1.0);
        assert!(pill_spans(&layout, BAR, title(-40.0, 10.0)).is_empty());
        assert!(pill_spans(&layout, BAR, title(2000.0, 10.0)).is_empty());
        assert!(pill_spans(&layout, BAR, title(100.0, 0.0)).is_empty());
        // Too narrow for the top and bottom rows, which are cut 3 points each side.
        assert_eq!(pill_spans(&layout, BAR, title(100.0, 6.0)).len(), 3);
        let edge = pill_spans(&layout, BAR, title(1270.0, 50.0));
        assert_eq!(edge[2], rect(1270, 3, 10, 18));
        // A bar cut short by a short desktop only draws the rows it has.
        let short = DesktopRect::new(0, 0, 1280, 10);
        let rows = pill_spans(&layout, short, title(130.0, 50.0));
        assert_eq!(rows.iter().map(|span| span.size.h).sum::<i32>(), 10);
    }

    #[test]
    fn the_pill_is_the_bar_colour_in_gray() {
        // Big Sur: (192, 192, 192) on (218, 218, 218).
        let (pill, bar) = (pill_color().components(), MENUBAR_COLOR.components());
        for channel in 0..3 {
            let ratio = pill[channel] / bar[channel];
            assert!((ratio - 192.0 / 218.0).abs() < 1e-6);
        }
        assert_eq!(pill[3], 1.0);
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

    #[test]
    fn at_scale_one_keeps_exact_and_maximized_centered() {
        let exact = Layout::at_scale(Size::from((1280, 800)), DESKTOP, 1.0);
        assert_eq!((exact.scale, exact.offset), (1.0, Point::from((0, 0))));

        let maximized = Layout::at_scale(Size::from((1920, 1080)), DESKTOP, 1.0);
        assert_eq!(
            (maximized.scale, maximized.offset),
            (1.0, Point::from((320, 140)))
        );
    }

    #[test]
    fn at_scale_two_handles_exact_and_maximized_vm_window() {
        let exact = Layout::at_scale(Size::from((2560, 1600)), DESKTOP, 2.0);
        assert_eq!((exact.scale, exact.offset), (2.0, Point::from((0, 0))));

        let maximized = Layout::at_scale(Size::from((3420, 2093)), DESKTOP, 2.0);
        assert_eq!(
            (maximized.scale, maximized.offset),
            (2.0, Point::from((430, 246)))
        );
        for fraction in [0.4, 0.6] {
            let pixel = (3420.0 * fraction, 2093.0 * fraction);
            let point = maximized.output_to_desktop(pixel.into());
            assert!(
                (1..1279).contains(&point.x) && (1..799).contains(&point.y),
                "{point:?}"
            );
        }
        assert_eq!(
            maximized.output_to_desktop((430.0, 246.0).into()),
            DesktopPoint::new(0, 0)
        );
        assert_eq!(
            maximized.output_to_desktop((1710.0, 1046.0).into()),
            DesktopPoint::new(640, 400)
        );
    }

    #[test]
    fn at_scale_supports_fractional_scales() {
        let one_five = Layout::at_scale(Size::from((1920, 1200)), DESKTOP, 1.5);
        assert_eq!(
            (one_five.scale, one_five.offset),
            (1.5, Point::from((0, 0)))
        );
        assert_eq!(
            one_five.point_to_output(DesktopPoint::new(100, 24)),
            Point::from((150, 36))
        );
        assert_eq!(
            one_five.output_to_desktop((150.0, 36.0).into()),
            DesktopPoint::new(100, 24)
        );

        let one_quarter = Layout::at_scale(Size::from((1600, 1000)), DESKTOP, 1.25);
        assert_eq!(
            (one_quarter.scale, one_quarter.offset),
            (1.25, Point::from((0, 0)))
        );
    }

    #[test]
    fn at_scale_shrinks_when_window_is_smaller_than_scaled_desktop() {
        let short = Layout::at_scale(Size::from((1920, 1020)), DESKTOP, 1.5);
        assert_eq!(short.scale, 1.275);
        assert_eq!(short.offset, Point::from((144, 0)));

        let transient = Layout::at_scale(Size::from((1280, 800)), DESKTOP, 2.0);
        assert_eq!(
            (transient.scale, transient.offset),
            (1.0, Point::from((0, 0)))
        );
    }

    #[test]
    fn at_scale_guards_invalid_scales_and_zero_outputs() {
        for bad in [0.0, -2.0, f64::NAN, f64::INFINITY] {
            let layout = Layout::at_scale(Size::from((1280, 800)), DESKTOP, bad);
            assert_eq!(layout.scale, 1.0);
        }

        let zero = Layout::at_scale(Size::from((0, 0)), DESKTOP, 2.0);
        assert_eq!(zero.scale, 2.0);
        assert_eq!(
            zero.output_to_desktop((10.0, 10.0).into()),
            DesktopPoint::new(645, 405)
        );
        assert_eq!(
            Layout::at_scale(Size::from((0, 0)), DesktopSize::new(0, 0), 1.0)
                .output_to_desktop((10.0, 10.0).into()),
            DesktopPoint::new(0, 0)
        );
    }

    #[test]
    fn magnification_depends_on_the_texture() {
        assert!(fractional_upscale(200, 300));
        assert!(!fractional_upscale(100, 300));
        assert!(!fractional_upscale(200, 400));
        assert!(!fractional_upscale(200, 150));
    }

    #[test]
    fn adjacent_spans_meet_seamlessly_at_fractional_scale() {
        let layout = Layout::at_scale(Size::from((1920, 1200)), DESKTOP, 1.5);
        let (x1, w1) = layout.span_to_output(1200.0, 25.0, layout.offset.x);
        let (x2, w2) = layout.span_to_output(1225.0, 25.0, layout.offset.x);
        assert_eq!(x1 + w1, x2);
        assert_eq!(x2 + w2, 1875);
    }

    #[test]
    fn backing_scale_picks_two_for_hidpi_outputs() {
        for hidpi in [1.25, 1.5, 2.0, 3.0] {
            assert_eq!(backing_scale(hidpi), DisplayScale::new(2), "{hidpi}");
        }
        for standard in [1.0, 0.75, 0.0, -2.0, f64::NAN, f64::INFINITY] {
            assert_eq!(backing_scale(standard), DisplayScale::new(1), "{standard}");
        }
    }
}
