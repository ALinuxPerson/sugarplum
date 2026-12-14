//! Screenshots over IPC: request validation, offscreen rendering, readback and PNG output.

use std::fs;
use std::path::{Path, PathBuf};

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTarget, GlesTexture};
use smithay::backend::renderer::{Bind, ExportMem, Frame, Offscreen, Renderer};
use smithay::utils::{Buffer, Rectangle, Size, Transform};

use crate::ipc::{IpcServer, ScreenshotRequest};
use crate::scene::{self, Layout, Scene};

/// Reply code: the file name is invalid.
pub const ERR_NAME: i32 = 1;
/// Reply code: the requested mode is not available on this backend.
pub const ERR_UNSUPPORTED: i32 = 2;
/// Reply code: the session is not active.
pub const ERR_INACTIVE: i32 = 3;
/// Reply code: rendering or readback failed.
pub const ERR_RENDER: i32 = 4;
/// Reply code: encoding or writing the file failed.
pub const ERR_WRITE: i32 = 5;

/// `glReadPixels` returns the row at GL y = 0 first. Smithay's `Transform::Normal` projection puts
/// the top of the logical image on that row (the same memory layout scanout expects), so the
/// readback is already top-first. Set this if the VM shows an upside-down image.
const READBACK_BOTTOM_FIRST: bool = false;

/// 1 to 23 bytes of `[A-Za-z0-9._-]`, no leading `.`, ending in `.png`.
pub fn valid_name(name: &str) -> bool {
    (1..=23).contains(&name.len())
        && !name.starts_with('.')
        && name.ends_with(".png")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// An opaque RGBA image, top row first.
pub struct Shot {
    pub rgba: Vec<u8>,
    pub size: (u32, u32),
}

pub struct Failure {
    pub code: i32,
    pub message: String,
}

impl Failure {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// Turn readback bytes (RGBA, 4 bytes per pixel) into an opaque top-first image.
pub fn normalize_readback(bytes: &[u8], size: (u32, u32), bottom_first: bool) -> Vec<u8> {
    let row = size.0 as usize * 4;
    let mut out = Vec::with_capacity(bytes.len());
    if bottom_first {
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
        .map_err(|e| Failure::new(ERR_WRITE, format!("png encode: {e}")))?;
    fs::create_dir_all(dir).map_err(|e| Failure::new(ERR_WRITE, format!("create dir: {e}")))?;
    let path = dir.join(name);
    let temp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    fs::write(&temp, &bytes).map_err(|e| Failure::new(ERR_WRITE, format!("write: {e}")))?;
    fs::rename(&temp, &path).map_err(|e| {
        let _ = fs::remove_file(&temp);
        Failure::new(ERR_WRITE, format!("rename: {e}"))
    })?;
    Ok(path)
}

/// Write the image (or report the failure), log the result and reply to the requester.
pub fn complete(
    ipc: &mut IpcServer,
    dir: &Path,
    request: &ScreenshotRequest,
    mode: &str,
    result: Result<Shot, Failure>,
) {
    let written =
        result.and_then(|shot| write_png(dir, &request.name, &shot).map(|p| (p, shot.size)));
    match written {
        Ok((path, size)) => {
            tracing::info!(
                "screenshot saved path={} size={}x{} mode={mode}",
                path.display(),
                size.0,
                size.1
            );
            ipc.reply_screenshot(request.pid, request.seq, 0, size);
        }
        Err(failure) => {
            tracing::warn!(
                "screenshot failed name={} error={}",
                request.name,
                failure.message
            );
            ipc.reply_screenshot(request.pid, request.seq, failure.code, (0, 0));
        }
    }
}

fn buffer_rect(size: (i32, i32)) -> Rectangle<i32, Buffer> {
    Rectangle::from_size(Size::from(size))
}

/// Read the whole framebuffer back as an opaque top-first RGBA image.
pub fn read_framebuffer(
    renderer: &mut GlesRenderer,
    target: &GlesTarget<'_>,
    size: (i32, i32),
) -> Result<Shot, Failure> {
    let render = |e: &dyn std::fmt::Debug| Failure::new(ERR_RENDER, format!("readback: {e:?}"));
    let mapping = renderer
        .copy_framebuffer(target, buffer_rect(size), Fourcc::Abgr8888)
        .map_err(|e| render(&e))?;
    let bytes = renderer.map_texture(&mapping).map_err(|e| render(&e))?;
    let size = (size.0 as u32, size.1 as u32);
    Ok(Shot {
        rgba: normalize_readback(bytes, size, READBACK_BOTTOM_FIRST),
        size,
    })
}

/// Render the desktop at scale 1 into an offscreen texture and read it back.
pub fn render_desktop(
    renderer: &mut GlesRenderer,
    scene: &mut Scene<GlesTexture>,
    ipc: &mut IpcServer,
    desktop: (i32, i32),
    cursor_at: Option<(i32, i32)>,
) -> Result<Shot, Failure> {
    let fail =
        |what: &str, e: &dyn std::fmt::Debug| Failure::new(ERR_RENDER, format!("{what}: {e:?}"));
    scene.import_dirty(renderer, ipc);
    if cursor_at.is_some() {
        scene.ensure_cursor(renderer);
    }
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, Size::from(desktop))
        .map_err(|e| fail("create buffer", &e))?;
    let mut target = renderer.bind(&mut texture).map_err(|e| fail("bind", &e))?;
    {
        let mut frame = renderer
            .render(&mut target, Size::from(desktop), Transform::Normal)
            .map_err(|e| fail("render", &e))?;
        scene::draw(
            &mut frame,
            scene,
            ipc,
            &Layout::identity(desktop),
            cursor_at,
        )
        .map_err(|e| fail("draw", &e))?;
        let sync = frame.finish().map_err(|e| fail("finish", &e))?;
        let _ = sync.wait();
    }
    read_framebuffer(renderer, &target, desktop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_png_names() {
        assert!(valid_name("a.png"));
        assert!(valid_name("desktop-1_after.png"));
        assert!(valid_name("123456789012345678.png")); // 22 bytes
    }

    #[test]
    fn rejects_bad_names() {
        assert!(!valid_name(""));
        assert!(!valid_name(".png"));
        assert!(!valid_name(".hidden.png"));
        assert!(!valid_name("noext"));
        assert!(!valid_name("a.PNG"));
        assert!(!valid_name("a b.png"));
        assert!(!valid_name("../x.png"));
        assert!(!valid_name("dir/x.png"));
        assert!(!valid_name("ünï.png"));
        assert!(!valid_name("123456789012345678901.png")); // 25 bytes
    }

    #[test]
    fn name_length_limit_is_23_bytes() {
        assert!(valid_name(&format!("{}.png", "a".repeat(19))));
        assert!(!valid_name(&format!("{}.png", "a".repeat(20))));
    }

    #[test]
    fn readback_forces_alpha_and_optionally_flips_rows() {
        let bytes = [1, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9, 0, 10, 11, 12, 0];
        let upright = normalize_readback(&bytes, (2, 2), false);
        assert_eq!(
            upright,
            [1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]
        );
        let flipped = normalize_readback(&bytes, (2, 2), true);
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
        let dir = std::env::temp_dir().join(format!("a4d-shot-test-{}", std::process::id()));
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
