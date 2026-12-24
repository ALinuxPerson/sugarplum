//! A client's windows: their ids, places, owners and hit tests, and the alpha, fades and transforms they are drawn with.

use std::time::Duration;

use sugarplum_models::{
    BackingType, DesktopPoint, HostTime, OrderPlace, Pid, PixelScale, Seq, TransformPlacement,
    WindowId, WindowLevel, WindowPoint, WindowTags,
};
use sugarplum_protocol::{ClientMessage, FadeProperty, Header, Hit, Metadata};
use sugarplum_windowserver_base::{HitStart, WindowHit, WindowKey, WindowTransform};

use crate::support::{
    Client, Server, add_window, add_window_quietly, connect, create, exchange, flush, geometry,
    key, move_to, order, rect, run, send, server, status_item,
};

#[test]
fn clients_query_each_others_windows_and_owners() {
    let mut server = server();
    let (a, a_connected) = connect(&mut server, 10);
    let (b, b_connected) = connect(&mut server, 20);
    let (a_id, b_id) = (a_connected.connection, b_connected.connection);
    let a_win = geometry(&mut server, a, create(0, 50, 40)).unwrap().wid;
    let b_win = geometry(&mut server, b, create(0, 50, 40)).unwrap().wid;
    assert_ne!(a_win, b_win);

    let bounds = |wid| ClientMessage::WindowBounds { wid };
    for (client, wid, x) in [(a, a_win, 100), (b, b_win, 200)] {
        let moved = geometry(&mut server, client, move_to(wid.0, x, 0)).unwrap();
        assert_eq!((moved.rect.origin.x, moved.rect.size.width), (x, 50));
        // A frame carrying the window's old origin.
        let _ = send(&mut server, client, flush(wid.0, 50, 40));
        let found = geometry(&mut server, client, bounds(wid)).unwrap().rect;
        assert_eq!(found, rect(x, 0, 50, 40));
        server.mark_presented((client.pid, wid));
    }

    for (client, wid, owner, x) in [(a, b_win, b_id, 200), (b, a_win, a_id, 100)] {
        let found = geometry(&mut server, client, bounds(wid)).unwrap();
        assert_eq!(
            (found.wid, found.rect.origin.x, found.rect.size.width),
            (wid, x, 50)
        );
        let at = ClientMessage::WindowAt {
            point: DesktopPoint::new(x + 10, 10),
        };
        let hit: Hit = exchange(&mut server, client, at).body().unwrap();
        assert_eq!((hit.wid, hit.owner, hit.origin.x), (wid, owner, x));
    }

    let _ = send(&mut server, a, ClientMessage::Release { wid: a_win });
    assert_eq!(geometry(&mut server, a, bounds(a_win)), None);
    let _ = server.disconnect(b.id);
    assert_eq!(geometry(&mut server, a, bounds(b_win)), None);
    let at = ClientMessage::WindowAt {
        point: DesktopPoint::new(210, 0),
    };
    let empty: Hit = exchange(&mut server, a, at).body().unwrap();
    assert_eq!(empty, Hit::default());
}

#[test]
fn server_owns_window_metadata_and_placement() {
    let mut server = server();
    let (owner, owner_connected) = connect(&mut server, 10);
    let (observer, _) = connect(&mut server, 20);
    let request = ClientMessage::Create {
        wid: WindowId::NONE,
        rect: rect(-1, 800, 50, 40),
        backing_type: BackingType::Other(3),
    };
    let created = geometry(&mut server, owner, request).unwrap();
    let wid = created.wid;
    assert_eq!(created.rect.origin, DesktopPoint::new(120, 120));
    let request = ClientMessage::Shape {
        wid,
        rect: rect(700, 600, 60, 30),
        keep_origin: true,
    };
    let shape = geometry(&mut server, owner, request).unwrap();
    assert_eq!(shape.rect, rect(120, 120, 60, 30));

    let mut set = [0; 16];
    set[0] = 0b110;
    set[15] = 0xff;
    let mut clear = [0; 16];
    clear[0] = 0b010;
    let tags = |mask, clear| ClientMessage::WindowTags {
        wid,
        mask: WindowTags(mask),
        clear,
    };
    for request in [
        ClientMessage::Level {
            wid,
            level: WindowLevel::Other(10),
        },
        ClientMessage::Order {
            wid,
            place: OrderPlace::Above,
            relative_to: WindowId::NONE,
        },
        ClientMessage::WindowOpacity { wid, opaque: false },
        ClientMessage::WindowResolution {
            wid,
            resolution: PixelScale::new(1.5),
        },
        tags(set, false),
        tags(clear, true),
    ] {
        let _ = send(&mut server, owner, request);
    }

    // The other connection can inspect the window, but cannot mutate it.
    let opaque = ClientMessage::WindowOpacity { wid, opaque: true };
    let _ = send(&mut server, observer, opaque);
    let movement = move_to(wid.0, 0, 0);
    assert_eq!(geometry(&mut server, observer, movement.clone()), None);
    let query = ClientMessage::WindowMetadata { wid };
    let meta: Metadata = exchange(&mut server, observer, query.clone())
        .body()
        .unwrap();
    let mut expected_tags = [0; 16];
    expected_tags[0] = 4;
    expected_tags[15] = 255;
    assert_eq!(
        meta,
        Metadata {
            wid,
            level: WindowLevel::Other(10),
            backing_type: BackingType::Other(3),
            ordered: true,
            opaque: false,
            owner: owner_connected.connection,
            tags: WindowTags(expected_tags),
            resolution: PixelScale::new(1.5),
        }
    );

    let _ = send(&mut server, owner, status_item(wid.0, true));
    let moved = geometry(&mut server, owner, movement).unwrap();
    assert_eq!(moved.rect.origin, DesktopPoint::new(1220, 0));
    let status: Metadata = exchange(&mut server, observer, query).body().unwrap();
    assert_eq!((status.level, status.ordered), (WindowLevel::Status, true));
}

#[test]
fn a_client_cannot_hold_more_than_its_window_limit() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    for _ in 0..64 {
        assert!(geometry(&mut server, app, create(0, 1, 1)).is_some());
    }
    assert_eq!(geometry(&mut server, app, create(0, 1, 1)), None);
}

#[test]
fn a_socket_stays_bound_to_its_first_process() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    let other = Client {
        pid: Pid(11),
        ..app
    };
    let header = Header {
        pid: other.pid,
        seq: Seq(42),
    };
    let fx = server.handle(app.id, header, create(0, 5, 5), &[]);
    assert!(fx.deliveries.is_empty());
    assert!(server.window(key(11, 100)).is_none());
    assert!(!server.identify(app.id, Pid::default()));
    // The refused request did not use up a window number.
    let created = geometry(&mut server, app, create(0, 5, 5)).unwrap();
    assert_eq!(created.wid, WindowId(100));
}

#[test]
fn a_hit_test_finds_the_window_or_the_menu_bar_from_where_it_starts() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let app = add_window(
        &mut server,
        a,
        "App",
        WindowLevel::Normal,
        rect(100, 0, 200, 200),
    );
    let menu = add_window(
        &mut server,
        b,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(150, 10, 100, 100),
    );
    let on_all = DesktopPoint::new(160, 15);
    let found = |server: &Server, point, start| server.hit_test(point, start).map(|hit| hit.wid);
    let hit = |wid, owner, x, y| WindowHit {
        wid,
        owner,
        point: WindowPoint::new(x, y),
    };
    // The menu is above the bar, and the bar above the app's window, whose owner has the bar.
    assert_eq!(
        server.hit_test(on_all, HitStart::Front),
        Some(hit(menu.1, Some(b.id), 10, 5))
    );
    let bar = Some(hit(WindowId::MENU_BAR, Some(a.id), 160, 15));
    for start in [HitStart::Below(menu.1), HitStart::At(WindowId::MENU_BAR)] {
        assert_eq!(server.hit_test(on_all, start), bar, "{start:?}");
    }
    assert_eq!(
        server.hit_test(on_all, HitStart::Below(WindowId::MENU_BAR)),
        Some(hit(app.1, Some(a.id), 60, 15))
    );
    // The start window itself is looked at, and what is in front of it is not.
    assert_eq!(found(&server, on_all, HitStart::At(menu.1)), Some(menu.1));
    assert_eq!(found(&server, on_all, HitStart::At(app.1)), Some(app.1));
    assert_eq!(found(&server, on_all, HitStart::Below(app.1)), None);
    // Nothing is at the point.
    let nowhere = DesktopPoint::new(900, 700);
    assert_eq!(found(&server, nowhere, HitStart::Front), None);
    // An unknown window, and one that is not ordered in, start at the front.
    let _ = send(
        &mut server,
        a,
        ClientMessage::Order {
            wid: app.1,
            place: OrderPlace::Out,
            relative_to: WindowId::NONE,
        },
    );
    for start in [HitStart::At(WindowId(9999)), HitStart::Below(app.1)] {
        assert_eq!(found(&server, on_all, start), Some(menu.1), "{start:?}");
    }
    // One that is ordered in and has not been drawn is not on screen, so nothing is found.
    let undrawn = geometry(&mut server, a, create(0, 10, 10)).unwrap().wid;
    let _ = send(
        &mut server,
        a,
        ClientMessage::Order {
            wid: undrawn,
            place: OrderPlace::Above,
            relative_to: WindowId::NONE,
        },
    );
    assert!(server.find_window(undrawn).unwrap().is_ordered_in());
    assert_eq!(found(&server, on_all, HitStart::At(undrawn)), None);
}

const fn fade_property(wid: WindowId, property: FadeProperty) -> ClientMessage {
    ClientMessage::WindowFade { wid, property }
}

/// An app with a normal window and a menu that has been told to fade out over 236 ms.
fn fading_menu(on_order_out: bool) -> (Server, Client, WindowKey, WindowKey) {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    let window = add_window(
        &mut server,
        app,
        "Window",
        WindowLevel::Normal,
        rect(0, 0, 400, 400),
    );
    let menu = add_window(
        &mut server,
        app,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(100, 100, 100, 100),
    );
    for property in [
        FadeProperty::Duration(Duration::from_millis(236)),
        FadeProperty::OnOrderOut(on_order_out),
    ] {
        let _ = send(&mut server, app, fade_property(menu.1, property));
    }
    (server, app, window, menu)
}

const MS: Duration = Duration::from_millis(1);

#[test]
fn a_menu_ordered_out_with_the_fade_property_stays_drawn_but_gone_for_everything_else() {
    let (mut server, app, window, menu) = fading_menu(true);
    assert_eq!(server.window_at(DesktopPoint::new(150, 150)), Some(menu));
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    let fading = server.window(menu).unwrap();
    assert!(fading.is_fading());
    // Drawn, with full opacity until the first tick times the fade.
    assert!(server.drawn_windows().any(|win| win.key() == menu));
    assert!((fading.alpha() - 1.0).abs() < f32::EPSILON);
    // Logically ordered out: no hit, no focus, not an open menu, not on screen.
    assert!(!server.visible_windows().any(|win| win.key() == menu));
    assert_eq!(server.window_at(DesktopPoint::new(150, 150)), Some(window));
    assert_eq!(server.front_window(), Some(window));
    assert!(server.fading());

    // The curve (1 + cos(pi t)) / 2: full, half, then gone at the duration.
    assert!(server.tick(HostTime::new(1_000 * MS)));
    assert!((server.window(menu).unwrap().alpha() - 1.0).abs() < 1e-6);
    assert!(server.tick(HostTime::new(1_000 * MS + 118 * MS)));
    assert!((server.window(menu).unwrap().alpha() - 0.5).abs() < 1e-3);
    let _ = server.tick(HostTime::new(1_000 * MS + 236 * MS));
    assert!(!server.fading());
    assert!(!server.drawn_windows().any(|win| win.key() == menu));
    assert!(
        !server.tick(HostTime::new(2_000 * MS)),
        "nothing is fading, so nothing changes"
    );
}

#[test]
fn a_second_order_out_an_order_in_or_a_false_property_end_the_fade_at_once() {
    let (mut server, app, _, menu) = fading_menu(true);
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    let _ = server.tick(HostTime::new(1_000 * MS));
    let _ = server.tick(HostTime::new(1_000 * MS + 100 * MS));
    assert!(server.window(menu).unwrap().alpha() < 1.0);
    // The second order-out HIToolbox makes when its own timer ends.
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    assert!(!server.fading() && !server.drawn_windows().any(|win| win.key() == menu));

    // An order-in cancels the fade, shows the window at full opacity and hits it again.
    let (mut server, app, _, menu) = fading_menu(true);
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    let _ = server.tick(HostTime::new(1_000 * MS));
    let _ = server.tick(HostTime::new(1_000 * MS + 100 * MS));
    let _ = run(&mut server, order(app, menu, OrderPlace::Above));
    let shown = server.window(menu).unwrap();
    assert!(!shown.is_fading() && (shown.alpha() - 1.0).abs() < f32::EPSILON);
    assert!(server.visible_windows().any(|win| win.key() == menu));
    assert_eq!(server.window_at(DesktopPoint::new(150, 150)), Some(menu));

    // Without the property, or with it set back to false, there is no fade.
    let (mut server, app, _, menu) = fading_menu(false);
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    assert!(!server.fading() && !server.drawn_windows().any(|win| win.key() == menu));
    let (mut server, app, _, menu) = fading_menu(true);
    let _ = send(
        &mut server,
        app,
        fade_property(menu.1, FadeProperty::OnOrderOut(false)),
    );
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    assert!(!server.fading());
}

#[test]
fn a_fade_goes_with_its_client() {
    let (mut server, app, _, menu) = fading_menu(true);
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    assert!(server.fading());
    let _ = server.disconnect(app.id);
    assert!(!server.fading());
    assert!(server.window(menu).is_none());
}

#[test]
fn a_window_fades_to_its_alpha_and_back_from_it_when_ordered_out() {
    let (mut server, app, window, menu) = fading_menu(true);
    let fade = Duration::from_millis(200);
    let alpha = |server: &Server| server.window(menu).unwrap().alpha();
    assert!(server.set_window_alpha(menu, 0.0, Duration::ZERO));
    assert!(!server.fading());
    assert!(!server.set_window_alpha(menu, f32::NAN, Duration::ZERO));
    assert!(!server.set_window_alpha(key(10, 999), 0.5, Duration::ZERO));
    let _ = server.set_window_alpha(menu, 0.8, fade);
    assert!(server.fading() && server.tick(HostTime::new(1_000 * MS)));
    assert!(server.tick(HostTime::new(1_100 * MS)));
    assert!((alpha(&server) - 0.4).abs() < 1e-3);
    // Raising it does not end the fade, and it takes clicks all the while.
    let _ = run(&mut server, order(app, menu, OrderPlace::Above));
    assert!(server.fading());
    assert_eq!(server.window_at(DesktopPoint::new(150, 150)), Some(menu));
    assert!(server.tick(HostTime::new(1_200 * MS)));
    assert!(!server.fading() && (alpha(&server) - 0.8).abs() < 1e-6);
    // Ordered out it fades from there, and is as opaque as before when it is back.
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    assert!(server.tick(HostTime::new(2_000 * MS)));
    assert!((alpha(&server) - 0.8).abs() < 1e-6);
    assert!(server.tick(HostTime::new(2_118 * MS)));
    assert!((alpha(&server) - 0.4).abs() < 1e-3);
    assert!(server.tick(HostTime::new(2_236 * MS)));
    assert!(!server.drawn_windows().any(|win| win.key() == menu));
    let _ = run(&mut server, order(app, menu, OrderPlace::Above));
    assert!((alpha(&server) - 0.8).abs() < 1e-6);
    // A window without the order-out fade goes at once, whatever its alpha was on the way to.
    let _ = server.set_window_alpha(window, 0.5, fade);
    let _ = run(&mut server, order(app, window, OrderPlace::Out));
    assert!(!server.fading() && !server.drawn_windows().any(|win| win.key() == window));
}

#[test]
fn a_transform_changes_where_a_window_is_drawn_and_nothing_else() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    let bounds = rect(100, 100, 200, 100);
    let window = add_window(&mut server, app, "Window", WindowLevel::Normal, bounds);
    let halved = WindowTransform {
        options: 0,
        // Half the size about the centre: the inverse is twice the scale, less half of the size.
        transform: euclid::Transform2D::new(2.0, 0.0, 0.0, 2.0, -100.0, -50.0),
    };
    let placement = TransformPlacement(0x800_0000);
    assert_eq!(
        server.set_window_transform(window, placement, halved),
        Ok(true)
    );
    let win = server.window(window).unwrap();
    assert_eq!(win.picture(), rect(150, 125, 100, 50).to_f64());
    assert_eq!(win.rect(), bounds);
    // A click beside the picture is still in the window.
    assert_eq!(
        server.window_at(DesktopPoint::new(105, 105)),
        Some(window),
        "the frame takes the clicks"
    );
    // The picture goes with the window.
    geometry(&mut server, app, move_to(window.1.0, 110, 100)).expect("moved");
    let win = server.window(window).unwrap();
    assert_eq!(win.picture(), rect(160, 125, 100, 50).to_f64());
    let identity = WindowTransform {
        options: 0,
        transform: euclid::Transform2D::identity(),
    };
    assert_eq!(
        server.set_window_transform(window, placement, identity),
        Ok(true)
    );
    let win = server.window(window).unwrap();
    assert_eq!(win.picture(), win.rect().to_f64());
    let unknown = server.set_window_transform(key(10, 999), placement, halved);
    assert_eq!(unknown, Ok(false));
}

#[test]
fn a_window_snaps_to_the_windows_that_can_be_seen_up_to_its_level_and_to_the_dock() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    let mut add = |title: &str, level, bounds| {
        let window = add_window(&mut server, app, title, level, bounds);
        (window, bounds)
    };
    let normal = WindowLevel::Normal;
    // Back to front.
    let _covered = add("Covered", normal, rect(610, 110, 50, 50));
    let (faint, faint_at) = add("Faint", normal, rect(0, 400, 300, 200));
    let (_, partly_at) = add("Partly covered", normal, rect(500, 100, 200, 300));
    let (_, cover_at) = add("Cover", normal, rect(600, 100, 200, 300));
    let (asking, _) = add("Asking", normal, rect(100, 50, 600, 500));
    let (_, floating_at) = add("Floating", WindowLevel::Floating, rect(900, 50, 100, 100));
    let snapping = |server: &Server| server.snapping_rects(asking.1).unwrap();
    // Front to back, without the one behind another, the one above its level, or itself.
    assert_eq!(snapping(&server), [cover_at, partly_at, faint_at]);
    let from_above = server.snapping_rects(WindowId(asking.1.0 + 1)).unwrap();
    assert!(from_above.len() == 3 && !from_above.contains(&floating_at));
    for (alpha, shown) in [(0.19, false), (0.2, true)] {
        server.set_window_alpha(faint, alpha, Duration::ZERO);
        assert_eq!(snapping(&server).contains(&faint_at), shown, "{alpha}");
    }
    assert_eq!(server.snapping_rects(WindowId(9999)), None);
    // The Dock is last: where its pixels are.
    let (dock, _) = connect(&mut server, 20);
    let dock_at = rect(0, 700, 1280, 100);
    let key = add_window_quietly(&mut server, dock, "Dock", WindowLevel::Dock, dock_at);
    let frame = vec![255; 1280 * 100 * 4];
    server.backings().staged.borrow_mut().insert(key, frame);
    let _ = send(&mut server, dock, flush(key.1.0, 1280, 100));
    assert_eq!(server.dock_bounds().rect, dock_at);
    assert_eq!(snapping(&server).last(), Some(&dock_at));
    assert_eq!(snapping(&server).len(), 4);
}
