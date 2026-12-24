//! The display and what is read off it: its scale, the pixels of the Dock, screenshots and the window list.

use sugarplum_models::{
    DesktopPoint, DesktopRect, DesktopSize, DisplayConfig, DisplayScale, DockOrientation,
    DockReason, OrderPlace, PixelScale, PixelSize, RefreshRate, ScreenshotError, ScreenshotFlags,
    Seq, Stride, WindowId, WindowLevel,
};
use sugarplum_protocol::{ClientMessage, DockBounds, ServerMessage};
use sugarplum_windowserver_base::Backings;

use crate::support::{
    Server, add_window, connect, create, exchange, flush, geometry, rect, send, server,
    server_with_scale, server_with_size,
};

#[test]
fn dock_transparent_pixels_pass_through_to_window_below() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let square = rect(0, 0, 100, 100);
    let below = add_window(&mut server, a, "App", WindowLevel::Normal, square);
    let dock = add_window(&mut server, b, "Dock", WindowLevel::Dock, square);

    // Row 90, column 50 is opaque in the Dock's shelf.
    let mut pixels = vec![0; 100 * 100 * 4];
    pixels[(90 * 100 + 50) * 4 + 3] = 255;
    server.backings().staged.borrow_mut().insert(dock, pixels);
    let _ = send(&mut server, b, flush(dock.1.0, 100, 100));

    assert_eq!(server.window_at(DesktopPoint::new(50, 10)), Some(below));
    assert_eq!(server.window_at(DesktopPoint::new(50, 90)), Some(dock));
}

#[test]
fn a_dock_whose_buffer_is_shorter_than_its_frame_has_no_pixels() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    let (dock, _) = connect(&mut server, 20);
    let square = rect(0, 0, 100, 100);
    let below = add_window(&mut server, app, "App", WindowLevel::Normal, square);
    let window = add_window(&mut server, dock, "Dock", WindowLevel::Dock, square);
    let mut present = |len: usize| {
        let pixels = vec![255; len];
        server.backings().staged.borrow_mut().insert(window, pixels);
        let _ = send(&mut server, dock, flush(window.1.0, 100, 100));
        let bounds: DockBounds = exchange(&mut server, app, ClientMessage::DockBounds)
            .body()
            .expect("dock bounds");
        (server.window_at(DesktopPoint::new(50, 10)), bounds.rect)
    };
    let frame = 100 * 100 * 4;
    assert_eq!(present(frame), (Some(window), square));
    // The rows that are there do not count: the renderer does not draw such a frame either.
    let no_dock = DesktopRect::new(0, 800, 1280, 0);
    assert_eq!(present(frame - 1), (Some(below), no_dock));
}

#[test]
fn clients_share_display_mode_and_visible_dock_bounds() {
    let mut server = server_with_size(1440, 900);
    let (app, app_connected) = connect(&mut server, 10);
    let (dock, dock_connected) = connect(&mut server, 20);
    assert_ne!(app_connected.connection, dock_connected.connection);
    let display = DisplayConfig {
        size: DesktopSize::new(1440, 900),
        refresh: RefreshRate(60),
        scale: DisplayScale::new(1),
    };
    assert_eq!(app_connected.display, display);
    assert_eq!(dock_connected.display, display);

    let query = |server: &mut Server, client| {
        let bounds: DockBounds = exchange(server, client, ClientMessage::DockBounds)
            .body()
            .expect("dock bounds");
        assert_eq!(
            (bounds.orientation, bounds.reason),
            (DockOrientation::Bottom, DockReason::NONE)
        );
        bounds.rect
    };
    assert_eq!(query(&mut server, app), rect(0, 900, 1440, 0));
    let bounds = rect(30, 896, 10, 6);
    let window = add_window(&mut server, dock, "Dock", WindowLevel::Dock, bounds);
    let mut pixels = vec![0; 48 * 6];
    pixels[3] = 255;
    pixels[7] = 40;
    pixels[3 * 48 + 5 * 4 + 3] = 255;
    pixels[3 * 48 + 11 * 4 + 3] = 255; // Row padding.
    pixels[4 * 48 + 9 * 4 + 3] = 255; // Below the desktop.
    server.backings().staged.borrow_mut().insert(window, pixels);
    let padded = ClientMessage::Flush {
        wid: window.1,
        size: PixelSize::new(bounds.size.width, bounds.size.height),
        stride: Stride(48),
        generation: 1,
        frame: 2,
    };
    let _ = send(&mut server, dock, padded);
    assert_eq!(query(&mut server, app), rect(30, 896, 6, 4));
    assert_eq!(query(&mut server, dock), rect(30, 896, 6, 4));

    let order_out = ClientMessage::Order {
        wid: window.1,
        place: OrderPlace::Out,
        relative_to: WindowId::NONE,
    };
    let _ = send(&mut server, dock, order_out);
    assert_eq!(query(&mut server, app), rect(0, 900, 1440, 0));
}

#[test]
fn a_bad_screenshot_name_is_answered_at_once() {
    let mut server = server();
    let (tool, _) = connect(&mut server, 10);
    let request = |name: &str| ClientMessage::Screenshot {
        name: name.to_string(),
        flags: ScreenshotFlags::empty(),
    };
    let refused = send(&mut server, tool, request("../x.png"));
    assert!(refused.screenshots.is_empty());
    assert!(refused.deliveries.iter().any(|delivery| matches!(
        delivery.message,
        ServerMessage::Screenshot {
            result: Err(ScreenshotError::Name),
            ..
        }
    )));
    let accepted = send(&mut server, tool, request("x.png"));
    assert_eq!(accepted.screenshots[0].name, "x.png");
    let done = server.complete_screenshot(tool.pid, Seq::default(), Ok(()), (2, 3));
    assert!(matches!(
        done.deliveries[0].message,
        ServerMessage::Screenshot {
            result: Ok(()),
            width: 2,
            height: 3,
            ..
        }
    ));
}

#[test]
fn the_window_list_is_built_in_stacking_order_and_a_bad_name_is_answered_at_once() {
    let mut server = server();
    let (tool, _) = connect(&mut server, 10);
    let request = |name: &str| ClientMessage::WindowList {
        name: name.to_string(),
    };
    let refused = send(&mut server, tool, request("../x.json"));
    assert!(refused.window_lists.is_empty());
    assert!(refused.deliveries.iter().any(|delivery| matches!(
        delivery.message,
        ServerMessage::WindowList {
            result: Err(ScreenshotError::Name),
            ..
        }
    )));
    let accepted = send(&mut server, tool, request("x.json"));
    let list = &accepted.window_lists[0];
    assert_eq!(list.name, "x.json");
    let parsed: serde_json::Value = serde_json::from_str(&list.json).unwrap();
    assert_eq!(parsed["count"], list.count);
    assert_eq!(
        parsed["windows"].as_array().unwrap().len(),
        list.count as usize
    );
    let done = server.complete_window_list(list, Ok(()));
    assert!(matches!(
        done.deliveries[0].message,
        ServerMessage::WindowList { result: Ok(()), .. }
    ));
}

#[test]
fn retina_session_announces_scale_and_tracks_backing_pixels() {
    let mut server = server_with_scale(1280, 800, 2);
    let (app, connected) = connect(&mut server, 10);
    assert_eq!(
        connected.display,
        DisplayConfig {
            size: DesktopSize::new(1280, 800),
            refresh: RefreshRate(60),
            scale: DisplayScale::new(2),
        }
    );

    let wid = geometry(&mut server, app, create(0, 100, 50)).unwrap().wid;
    let _ = send(
        &mut server,
        app,
        ClientMessage::WindowResolution {
            wid,
            resolution: PixelScale::new(2.0),
        },
    );
    // Pre-resolution 1x flush is rejected because both window resolution and display scale are 2.
    assert!(!send(&mut server, app, flush(wid.0, 100, 50)).redraw);
    assert!(
        server
            .window((app.pid, wid))
            .unwrap()
            .backing_size()
            .is_empty()
    );

    // Valid 2x flush maps pixels and sets backing_size.
    server
        .backings()
        .staged
        .borrow_mut()
        .insert((app.pid, wid), vec![0xaa; 200 * 100 * 4]);
    assert!(send(&mut server, app, flush(wid.0, 200, 100)).redraw);
    let win = server.window((app.pid, wid)).unwrap();
    assert_eq!(win.rect().size, DesktopSize::new(100, 50));
    assert_eq!(win.backing_size(), PixelSize::new(200, 100));
    assert_eq!(win.stride(), Stride(800));
    assert!(server.backings().pixels((app.pid, wid)).is_some());

    // The display still requires 2x, so the same backing remains valid.
    let _ = send(
        &mut server,
        app,
        ClientMessage::WindowResolution {
            wid,
            resolution: PixelScale::new(1.0),
        },
    );
    assert!(server.backings().pixels((app.pid, wid)).is_some());
    // Same-sized replacement must unmap even when the next file is missing.
    let _ = send(
        &mut server,
        app,
        ClientMessage::Flush {
            wid,
            size: PixelSize::new(200, 100),
            stride: Stride(800),
            generation: 2,
            frame: 2,
        },
    );
    assert!(server.backings().pixels((app.pid, wid)).is_none());
    // A different destination size invalidates the backing.
    let _ = send(
        &mut server,
        app,
        ClientMessage::WindowResolution {
            wid,
            resolution: PixelScale::new(3.0),
        },
    );
    assert!(server.backings().pixels((app.pid, wid)).is_none());
    assert!(
        server
            .window((app.pid, wid))
            .unwrap()
            .backing_size()
            .is_empty()
    );
}

#[test]
fn retina_dock_uses_backing_pixels_for_hit_testing_and_bounds() {
    let mut server = server_with_scale(1440, 900, 2);
    let (app, _) = connect(&mut server, 10);
    let (dock, _) = connect(&mut server, 20);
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
    let _ = send(&mut server, dock, flush(full_dock.1.0, 200, 200));
    let _ = send(
        &mut server,
        dock,
        ClientMessage::WindowResolution {
            wid: full_dock.1,
            resolution: PixelScale::new(2.0),
        },
    );
    assert_eq!(server.window_at(DesktopPoint::new(50, 10)), Some(below));
    assert_eq!(server.window_at(DesktopPoint::new(50, 90)), Some(full_dock));

    // Replace with a 2x Dock window at the bottom edge with stride=96 (16 bytes row padding):
    // - Backing (1, 0) corresponds to desktop point (30, 896).
    // - Backing (10, 7) corresponds to desktop point (35, 899).
    // - Row padding (px 21) and below-desktop row (py 8 -> point 900) must be ignored.
    let _ = send(
        &mut server,
        dock,
        ClientMessage::Release { wid: full_dock.1 },
    );
    let bounds = rect(30, 896, 10, 6);
    let bounded = add_window(&mut server, dock, "DockBounded", WindowLevel::Dock, bounds);
    let _ = send(
        &mut server,
        dock,
        ClientMessage::WindowResolution {
            wid: bounded.1,
            resolution: PixelScale::new(2.0),
        },
    );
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
    let _ = send(
        &mut server,
        dock,
        ClientMessage::Flush {
            wid: bounded.1,
            size: PixelSize::new(20, 12),
            stride: Stride(stride as u32),
            generation: 1,
            frame: 2,
        },
    );
    let dock_bounds: DockBounds = exchange(&mut server, app, ClientMessage::DockBounds)
        .body()
        .expect("dock bounds");
    assert_eq!(dock_bounds.rect, rect(30, 896, 6, 4));
}
