//! The display and what is read off it: its scale and the pixels of the Dock.

use sugarplum_models::{
    BufferGeneration, DesktopPoint, DesktopRect, DesktopSize, DisplayConfig, DisplayScale,
    DockOrientation, DockReason, FrameNumber, OrderPlace, PixelScale, PixelSize, RefreshRate,
    Stride, WindowLevel,
};
use sugarplum_windowserver_base::{Backings, WindowKey};

use crate::support::{
    Server, act, add_window, connect, create, flush, order, rect, release, server,
    server_with_scale, server_with_size,
};

fn set_resolution(server: &mut Server, window: WindowKey, resolution: PixelScale) {
    let _ = act(server, |server, fx| {
        server.set_window_resolution(window, resolution, fx);
    });
}

#[test]
fn dock_transparent_pixels_pass_through_to_window_below() {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let square = rect(0, 0, 100, 100);
    let below = add_window(&mut server, a, "App", WindowLevel::Normal, square);
    let dock = add_window(&mut server, b, "Dock", WindowLevel::Dock, square);

    // Row 90, column 50 is opaque in the Dock's shelf.
    let mut pixels = vec![0; 100 * 100 * 4];
    pixels[(90 * 100 + 50) * 4 + 3] = 255;
    server.backings().staged.borrow_mut().insert(dock, pixels);
    flush(&mut server, dock, 100, 100);

    assert_eq!(server.window_at(DesktopPoint::new(50, 10)), Some(below));
    assert_eq!(server.window_at(DesktopPoint::new(50, 90)), Some(dock));
}

#[test]
fn a_dock_whose_buffer_is_shorter_than_its_frame_has_no_pixels() {
    let mut server = server();
    let app = connect(&mut server, 10);
    let dock = connect(&mut server, 20);
    let square = rect(0, 0, 100, 100);
    let below = add_window(&mut server, app, "App", WindowLevel::Normal, square);
    let window = add_window(&mut server, dock, "Dock", WindowLevel::Dock, square);
    let mut present = |len: usize| {
        let pixels = vec![255; len];
        server.backings().staged.borrow_mut().insert(window, pixels);
        flush(&mut server, window, 100, 100);
        let bounds = server.dock_bounds();
        (server.window_at(DesktopPoint::new(50, 10)), bounds)
    };
    let frame = 100 * 100 * 4;
    assert_eq!(present(frame), (Some(window), square));
    // The rows that are there do not count: the renderer does not draw such a frame either.
    let no_dock = DesktopRect::new(0, 800, 1280, 0);
    assert_eq!(present(frame - 1), (Some(below), no_dock));
}

#[test]
fn the_dock_is_where_its_visible_pixels_on_the_display_are() {
    let mut server = server_with_size(1440, 900);
    let dock = connect(&mut server, 20);
    let display = DisplayConfig {
        size: DesktopSize::new(1440, 900),
        refresh: RefreshRate(60),
        scale: DisplayScale::new(1),
    };
    assert_eq!(server.display(), display);

    let query = |server: &Server| {
        let place = server.dock_place();
        assert_eq!(
            (place.orientation, place.reason),
            (DockOrientation::Bottom, DockReason::NONE)
        );
        server.dock_bounds()
    };
    assert_eq!(query(&server), rect(0, 900, 1440, 0));
    let bounds = rect(30, 896, 10, 6);
    let window = add_window(&mut server, dock, "Dock", WindowLevel::Dock, bounds);
    let mut pixels = vec![0; 48 * 6];
    pixels[3] = 255;
    pixels[7] = 40;
    pixels[3 * 48 + 5 * 4 + 3] = 255;
    pixels[3 * 48 + 11 * 4 + 3] = 255; // Row padding.
    pixels[4 * 48 + 9 * 4 + 3] = 255; // Below the desktop.
    server.backings().staged.borrow_mut().insert(window, pixels);
    let size = PixelSize::new(bounds.size.width, bounds.size.height);
    server.flush_window(
        window,
        size,
        Stride(48),
        BufferGeneration(1),
        FrameNumber(2),
    );
    assert_eq!(query(&server), rect(30, 896, 6, 4));

    let _ = order(&mut server, window, OrderPlace::Out);
    assert_eq!(query(&server), rect(0, 900, 1440, 0));
}

#[test]
fn retina_session_announces_scale_and_tracks_backing_pixels() {
    let mut server = server_with_scale(1280, 800, 2);
    let app = connect(&mut server, 10);
    assert_eq!(
        server.display(),
        DisplayConfig {
            size: DesktopSize::new(1280, 800),
            refresh: RefreshRate(60),
            scale: DisplayScale::new(2),
        }
    );

    let window = create(&mut server, app, 100, 50);
    set_resolution(&mut server, window, PixelScale::new(2.0));
    // Pre-resolution 1x flush is rejected because both window resolution and display scale are 2.
    assert!(!flush(&mut server, window, 100, 50));
    assert!(server.window(window).unwrap().backing_size().is_empty());

    // Valid 2x flush maps pixels and sets backing_size.
    server
        .backings()
        .staged
        .borrow_mut()
        .insert(window, vec![0xaa; 200 * 100 * 4]);
    assert!(flush(&mut server, window, 200, 100));
    let win = server.window(window).unwrap();
    assert_eq!(win.rect().size, DesktopSize::new(100, 50));
    assert_eq!(win.backing_size(), PixelSize::new(200, 100));
    assert_eq!(win.stride(), Stride(800));
    assert!(server.backings().pixels(window).is_some());

    // The display still requires 2x, so the same backing remains valid.
    set_resolution(&mut server, window, PixelScale::new(1.0));
    assert!(server.backings().pixels(window).is_some());
    // Same-sized replacement must unmap even when the next file is missing.
    server.flush_window(
        window,
        PixelSize::new(200, 100),
        Stride(800),
        BufferGeneration(2),
        FrameNumber(2),
    );
    assert!(server.backings().pixels(window).is_none());
    // A different destination size invalidates the backing.
    set_resolution(&mut server, window, PixelScale::new(3.0));
    assert!(server.backings().pixels(window).is_none());
    assert!(server.window(window).unwrap().backing_size().is_empty());
}

#[test]
fn retina_dock_uses_backing_pixels_for_hit_testing_and_bounds() {
    let mut server = server_with_scale(1440, 900, 2);
    let app = connect(&mut server, 10);
    let dock = connect(&mut server, 20);
    let below = add_window(
        &mut server,
        app,
        "App",
        WindowLevel::Normal,
        rect(0, 0, 100, 100),
    );

    // At 2x, point (50, 90) maps to backing pixels (100..102, 180..182); mark subpixel (101, 181).
    let full_dock = add_window(
        &mut server,
        dock,
        "DockFull",
        WindowLevel::Dock,
        rect(0, 0, 100, 100),
    );
    let mut full_pixels = vec![0; 200 * 200 * 4];
    full_pixels[(181 * 200 + 101) * 4 + 3] = 255;
    server
        .backings()
        .staged
        .borrow_mut()
        .insert(full_dock, full_pixels);
    flush(&mut server, full_dock, 200, 200);
    set_resolution(&mut server, full_dock, PixelScale::new(2.0));
    assert_eq!(server.window_at(DesktopPoint::new(50, 10)), Some(below));
    assert_eq!(server.window_at(DesktopPoint::new(50, 90)), Some(full_dock));

    // Replace with a 2x Dock window at the bottom edge with stride=96 (16 bytes row padding):
    // - Backing (1, 0) corresponds to desktop point (30, 896).
    // - Backing (10, 7) corresponds to desktop point (35, 899).
    // - Row padding (px 21) and below-desktop row (py 8 -> point 900) must be ignored.
    let _ = release(&mut server, full_dock);
    let bounds = rect(30, 896, 10, 6);
    let bounded = add_window(&mut server, dock, "DockBounded", WindowLevel::Dock, bounds);
    set_resolution(&mut server, bounded, PixelScale::new(2.0));
    let stride = 96;
    let mut padded = vec![0; stride * 12];
    padded[7] = 255;
    padded[7 * stride + 10 * 4 + 3] = 255;
    padded[7 * stride + 21 * 4 + 3] = 255;
    padded[8 * stride + 18 * 4 + 3] = 255;
    server
        .backings()
        .staged
        .borrow_mut()
        .insert(bounded, padded);
    server.flush_window(
        bounded,
        PixelSize::new(20, 12),
        Stride(stride as u32),
        BufferGeneration(1),
        FrameNumber(2),
    );
    assert_eq!(server.dock_bounds(), rect(30, 896, 6, 4));
}
