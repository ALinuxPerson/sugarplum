//! Screenshots over IPC: request validation, offscreen rendering, readback and PNG output.

use std::fs;
use std::path::{Path, PathBuf};

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTarget, GlesTexture};
use smithay::backend::renderer::{Bind, ExportMem, Frame, Offscreen, Renderer, TextureFilter};
use smithay::utils::{Buffer, Physical, Rectangle, Size, Transform};
use sugarplum_models::{DesktopPoint, ScreenshotError};
use sugarplum_windowserver_base::mach::ScreenshotRequest;

use crate::compositor::{Compositor, Mappings};
use crate::scene::{self, Layout, Scene, physical_size};
use sugarplum_windowserver_base::mach::MachWindowServer;

/// `glReadPixels` returns the row at GL y = 0 first. Smithay's `Transform::Normal` projection puts
/// the top of the logical image on that row (the same memory layout scanout expects), so the
/// readback is already top-first. Set this if the VM shows an upside-down image.
const READBACK_ORDER: RowOrder = RowOrder::TopFirst;

/// An opaque RGBA image, top row first.
pub struct Shot {
    pub rgba: Vec<u8>,
    pub size: (u32, u32),
}

pub struct Failure {
    pub code: ScreenshotError,
    pub message: String,
}

impl Failure {
    pub fn new(code: ScreenshotError, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// Which row of an image its bytes start with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowOrder {
    /// The top row.
    TopFirst,
    /// The bottom row.
    BottomFirst,
}

/// Turn readback bytes (RGBA, 4 bytes per pixel) into an opaque top-first image.
pub fn normalize_readback(bytes: &[u8], size: (u32, u32), order: RowOrder) -> Vec<u8> {
    let row = size.0 as usize * 4;
    let mut out = Vec::with_capacity(bytes.len());
    if order == RowOrder::BottomFirst {
        for line in bytes.chunks_exact(row).rev() {
            out.extend_from_slice(line);
        }
    } else {
        out.extend_from_slice(bytes);
    }
    for alpha in out.iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
    out
}

pub fn encode_png(rgba: &[u8], size: (u32, u32)) -> Result<Vec<u8>, png::EncodingError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, size.0, size.1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(rgba)?;
    }
    Ok(out)
}

/// Write `<dir>/<name>` through a temporary file and a rename.
pub fn write_png(dir: &Path, name: &str, shot: &Shot) -> Result<PathBuf, Failure> {
    let bytes = encode_png(&shot.rgba, shot.size)
        .map_err(|e| Failure::new(ScreenshotError::Write, format!("png encode: {e}")))?;
    fs::create_dir_all(dir)
        .map_err(|e| Failure::new(ScreenshotError::Write, format!("create dir: {e}")))?;
    let path = dir.join(name);
    let temp = dir.join(format!(".screenshot-{}.tmp", std::process::id()));
    fs::write(&temp, &bytes)
        .map_err(|e| Failure::new(ScreenshotError::Write, format!("write: {e}")))?;
    fs::rename(&temp, &path).map_err(|e| {
        let _ = fs::remove_file(&temp);
        Failure::new(ScreenshotError::Write, format!("rename: {e}"))
    })?;
    Ok(path)
}

/// Write the image (or report the failure), log the result and reply to the requester.
pub fn complete(
    compositor: &mut Compositor,
    dir: &Path,
    request: &ScreenshotRequest,
    mode: &str,
    result: Result<Shot, Failure>,
) {
    let written = result
        .and_then(|shot| write_png(dir, request.name.as_str(), &shot).map(|p| (p, shot.size)));
    match written {
        Ok((path, size)) => {
            tracing::info!(
                "screenshot saved path={} size={}x{} mode={mode}",
                path.display(),
                size.0,
                size.1
            );
            compositor.complete_screenshot(request, Ok(size.into()));
        }
        Err(failure) => {
            tracing::warn!(
                "screenshot failed name={} error={}",
                request.name,
                failure.message
            );
            compositor.complete_screenshot(request, Err(failure.code));
        }
    }
}

/// Read the whole framebuffer back as an opaque top-first RGBA image.
pub fn read_framebuffer(
    renderer: &mut GlesRenderer,
    target: &GlesTarget<'_>,
    size: Size<i32, Physical>,
) -> Result<Shot, Failure> {
    let buffer = Rectangle::<i32, Buffer>::from_size(Size::from((size.w, size.h)));
    let render =
        |e: &dyn std::fmt::Debug| Failure::new(ScreenshotError::Render, format!("readback: {e:?}"));
    let mapping = renderer
        .copy_framebuffer(target, buffer, Fourcc::Abgr8888)
        .map_err(|e| render(&e))?;
    let bytes = renderer.map_texture(&mapping).map_err(|e| render(&e))?;
    let size = (size.w as u32, size.h as u32);
    Ok(Shot {
        rgba: normalize_readback(bytes, size, READBACK_ORDER),
        size,
    })
}

/// Render the desktop at its backing scale into an offscreen texture and read it back.
pub fn render_desktop(
    renderer: &mut GlesRenderer,
    scene: &mut Scene<GlesTexture>,
    server: &mut MachWindowServer<Mappings>,
    cursor_at: Option<DesktopPoint>,
) -> Result<Shot, Failure> {
    let fail = |what: &str, e: &dyn std::fmt::Debug| {
        Failure::new(ScreenshotError::Render, format!("{what}: {e:?}"))
    };
    let display = server.server().display();
    let pixel_size = physical_size(display.pixel_size());
    let layout = Layout::at_scale(pixel_size, server.server().desktop(), display.scale().get());
    renderer
        .upscale_filter(TextureFilter::Nearest)
        .map_err(|e| fail("upscale filter", &e))?;
    scene.import_dirty(renderer, server);
    if cursor_at.is_some() {
        scene.ensure_cursor(renderer);
    }
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, Size::from((pixel_size.w, pixel_size.h)))
        .map_err(|e| fail("create buffer", &e))?;
    let mut target = renderer.bind(&mut texture).map_err(|e| fail("bind", &e))?;
    {
        let mut frame = renderer
            .render(&mut target, pixel_size, Transform::Normal)
            .map_err(|e| fail("render", &e))?;
        scene::draw(&mut frame, scene, server.server(), &layout, cursor_at)
            .map_err(|e| fail("draw", &e))?;
        let sync = frame.finish().map_err(|e| fail("finish", &e))?;
        let _ = sync.wait();
    }
    read_framebuffer(renderer, &target, pixel_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readback_forces_alpha_and_optionally_flips_rows() {
        let bytes = [1, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9, 0, 10, 11, 12, 0];
        let upright = normalize_readback(&bytes, (2, 2), RowOrder::TopFirst);
        assert_eq!(
            upright,
            [1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]
        );
        let flipped = normalize_readback(&bytes, (2, 2), RowOrder::BottomFirst);
        assert_eq!(
            flipped,
            [7, 8, 9, 255, 10, 11, 12, 255, 1, 2, 3, 255, 4, 5, 6, 255]
        );
    }

    #[test]
    fn png_of_a_tiny_buffer_round_trips() {
        let rgba = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 9, 9, 9, 255];
        let bytes = encode_png(&rgba, (2, 2)).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let mut reader = png::Decoder::new(std::io::Cursor::new(&bytes))
            .read_info()
            .unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (2, 2));
        assert_eq!(&buf[..16], &rgba);
    }

    #[test]
    fn write_png_is_atomic_and_leaves_no_temp_file() {
        let dir = std::env::temp_dir().join(format!("sugarplum-shot-test-{}", std::process::id()));
        let shot = Shot {
            rgba: vec![0, 0, 0, 255],
            size: (1, 1),
        };
        let path = write_png(&dir, "one.png", &shot).ok().unwrap();
        assert!(path.is_file());
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["one.png"]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
