//! A client's windows: their ids, places, owners and hit tests, and the alpha, fades and transforms they are drawn with.

use std::time::Duration;

use euclid::Transform2D;
use sugarplum_models::{
    BufferGeneration, DesktopPoint, FrameNumber, HostTime, OrderPlace, Pid, PixelScale, PixelSize,
    Stride, TransformPlacement, WindowId, WindowLevel, WindowPoint,
};
use sugarplum_skylight_protocol::window::{
    FadeTime, FoundWindow, PropertyValue, SetWindowHasAlpha, SetWindowListAlpha, SetWindowTransform,
};
use sugarplum_windowserver_base::WindowKey;

use crate::support::{
    Client, HitStart, Server, add_window, add_window_quietly, connect, create, create_at, flush,
    flush_frame, hit_test, move_to, order, rect, release, resize, send_for, server, set_level,
    set_property, set_resolution, set_title, status_item,
};

#[test]
fn windows_have_numbers_places_and_owners_of_their_own() {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let a_win = create(&mut server, a, 50, 40);
    let b_win = create(&mut server, b, 50, 40);
    assert_ne!(a_win.1, b_win.1);
    for (window, x) in [(a_win, 100), (b_win, 200)] {
        let _ = move_to(&mut server, window, x, 0);
        let _ = order(&mut server, window, OrderPlace::Above);
        flush(&mut server, window, 50, 40);
        server.mark_presented(window);
    }
    for (owner, window, x) in [(a, a_win, 100), (b, b_win, 200)] {
        let found = server.find_window(window.1).unwrap();
        assert_eq!((found.key(), found.owner()), (window, owner.id));
        assert_eq!(found.rect(), rect(x, 0, 50, 40));
        let hit = hit_test(&mut server, DesktopPoint::new(x + 10, 30), HitStart::Front);
        let expected = FoundWindow {
            wid: window.1,
            owner: owner.id,
            point: WindowPoint::new(10, 30),
        };
        assert_eq!(hit, Some(expected));
    }
    let _ = release(&mut server, a_win);
    assert!(server.find_window(a_win.1).is_none());
    let _ = server.disconnect(b.id);
    assert!(server.find_window(b_win.1).is_none());
    assert_eq!(server.window_at(DesktopPoint::new(210, 30)), None);
}

#[test]
fn a_window_keeps_what_is_set_on_it_and_a_status_item_its_place_and_level() {
    let mut server = server();
    let owner = connect(&mut server, 10);
    let window = create_at(&mut server, owner, rect(-1, 800, 50, 40));
    let rect_of = |server: &Server| server.window(window).unwrap().rect();
    assert_eq!(rect_of(&server), rect(-1, 800, 50, 40));
    let _ = resize(&mut server, window, 60, 30);
    assert_eq!(rect_of(&server), rect(-1, 800, 60, 30));

    let _ = set_level(&mut server, window, WindowLevel::Other(10));
    let _ = order(&mut server, window, OrderPlace::Above);
    let has_alpha = SetWindowHasAlpha {
        wid: window.1,
        has_alpha: true,
    };
    let _ = send_for(&mut server, window, &has_alpha);
    let _ = set_resolution(&mut server, window, 1.5);

    let win = server.window(window).unwrap();
    assert_eq!(win.level(), WindowLevel::Other(10));
    assert!(win.is_ordered_in() && win.has_alpha());
    assert_eq!(win.owner(), owner.id);
    assert_eq!(win.resolution(), PixelScale::new(1.5));

    let _ = status_item(&mut server, owner, window);
    let _ = move_to(&mut server, window, 0, 0);
    assert_eq!(rect_of(&server).origin, DesktopPoint::new(1220, 0));
    let win = server.window(window).unwrap();
    assert_eq!(
        (win.level(), win.is_ordered_in()),
        (WindowLevel::Status, true)
    );
}

#[test]
fn a_window_is_shown_while_it_is_ordered_in_and_never_because_of_a_frame() {
    let mut server = server();
    let app = connect(&mut server, 10);
    let window = create(&mut server, app, 50, 40);
    let mut generation = BufferGeneration::default();
    let mut draw = |server: &mut Server| {
        generation = generation.next();
        let size = PixelSize::new(50, 40);
        assert!(flush_frame(
            server,
            window,
            size,
            Stride(0),
            generation,
            FrameNumber(generation.0)
        ));
        assert!(server.dirty_windows().any(|win| win.key() == window));
        server.mark_presented(window);
    };
    let assert_shown = |server: &Server, shown: bool| {
        let win = server.window(window).unwrap();
        assert_eq!(win.is_ordered_in(), shown);
        assert_eq!(win.backing_size(), PixelSize::new(50, 40));
        assert_eq!(server.drawn_windows().count(), usize::from(shown));
        let at = shown.then_some(window);
        assert_eq!(server.window_at(DesktopPoint::new(10, 30)), at);
        assert_eq!(server.front_window(), at);
        let (list, _) = server.window_list();
        let listed = &list["windows"][0];
        assert_eq!(
            (&listed["ordered_in"], &listed["onscreen"]),
            (&shown.into(), &shown.into())
        );
    };
    // The frames of a window that is not ordered in, before the first time and after, are kept for when it is.
    for _ in 0..2 {
        draw(&mut server);
        assert_shown(&server, false);
        let _ = order(&mut server, window, OrderPlace::Above);
        assert_shown(&server, true);
        let _ = order(&mut server, window, OrderPlace::Out);
        assert_shown(&server, false);
    }
    // Ordered in first, it is on screen from its first frame.
    let early = create(&mut server, app, 50, 40);
    let _ = order(&mut server, early, OrderPlace::Above);
    assert!(server.window(early).unwrap().is_ordered_in());
    assert_eq!(server.drawn_windows().count(), 0);
    flush(&mut server, early, 50, 40);
    server.mark_presented(early);
    assert_eq!(server.front_window(), Some(early));
}

#[test]
fn a_new_window_off_screen_or_with_no_extent_stays_where_its_app_put_it() {
    let mut server = server();
    let app = connect(&mut server, 10);
    let mut create_shown = |bounds| {
        let window = create_at(&mut server, app, bounds);
        let _ = order(&mut server, window, OrderPlace::Above);
        flush(&mut server, window, bounds.size.width, bounds.size.height);
        server.mark_presented(window);
        assert_eq!(server.window(window).unwrap().rect(), bounds);
        window
    };
    let left = create_shown(rect(-30, 100, 50, 40));
    let _far = create_shown(rect(i32::MIN, i32::MAX, 50, 40));
    let _empty = create_shown(rect(300, 300, 0, 0));
    let dot = create_shown(rect(300, 300, 1, 1));
    let _empty_above = create_shown(rect(300, 300, 0, 0));

    let mut hit = |x, y| hit_test(&mut server, DesktopPoint::new(x, y), HitStart::Front);
    let on = |window: WindowKey, x, y| FoundWindow {
        wid: window.1,
        owner: app.id,
        point: WindowPoint::new(x, y),
    };
    // Only the part that is on the desktop can be pressed.
    assert_eq!(hit(0, 100), Some(on(left, 30, 0)));
    assert_eq!(hit(20, 100), None);
    assert_eq!(hit(300, 300), Some(on(dot, 0, 0)));
    for (x, y) in [(301, 300), (300, 301), (120, 120), (0, 799)] {
        assert_eq!(hit(x, y), None, "{x},{y}");
    }
}

#[test]
fn a_change_of_a_window_that_is_gone_does_nothing() {
    let mut server = server();
    let app = connect(&mut server, 10);
    let window = create(&mut server, app, 50, 40);
    let _ = release(&mut server, window);
    for fx in [
        resize(&mut server, window, 5, 5),
        move_to(&mut server, window, 5, 5),
        set_title(&mut server, window, "Gone"),
        set_level(&mut server, window, WindowLevel::Floating),
        set_resolution(&mut server, window, 2.0),
        order(&mut server, window, OrderPlace::Above),
    ] {
        assert!(!fx.redraw && fx.events.is_empty());
    }
    assert!(server.window(window).is_none());
}

#[test]
fn the_window_list_has_the_windows_of_all_front_to_back() {
    let mut server = server();
    let (a, b) = (connect(&mut server, 10), connect(&mut server, 20));
    let bounds = rect(200, 100, 100, 50);
    let back = add_window(&mut server, a, "Back", WindowLevel::Normal, bounds);
    let front = add_window(&mut server, b, "Front", WindowLevel::Normal, bounds);
    let out = add_window(&mut server, b, "Out", WindowLevel::Normal, bounds);
    let _ = order(&mut server, out, OrderPlace::Out);
    let (list, count) = server.window_list();
    assert_eq!((&list["count"], count), (&3.into(), 3));
    let listed: Vec<_> = list["windows"].as_array().unwrap().iter().collect();
    let numbers: Vec<_> = listed.iter().map(|win| &win["number"]).collect();
    assert_eq!(numbers, [front.1.0, back.1.0, out.1.0]);
    let on_screen: Vec<_> = listed.iter().map(|win| &win["onscreen"]).collect();
    assert_eq!(on_screen, [true, true, false]);
    assert_eq!(
        (&listed[1]["title"], &listed[1]["owner_pid"]),
        (&"Back".into(), &10.into())
    );
    assert_eq!(server.connection_windows(b.id), 2);
}

#[test]
fn a_hit_test_finds_the_window_or_the_menu_bar_from_where_it_starts() {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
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
    let found =
        |server: &mut Server, point, start| hit_test(server, point, start).map(|hit| hit.wid);
    let hit = |wid, owner, x, y| FoundWindow {
        wid,
        owner,
        point: WindowPoint::new(x, y),
    };
    // The menu is above the bar, and the bar above the app's window, whose owner has the bar.
    assert_eq!(
        hit_test(&mut server, on_all, HitStart::Front),
        Some(hit(menu.1, b.id, 10, 5))
    );
    let bar = Some(hit(WindowId::MENU_BAR, a.id, 160, 15));
    for start in [HitStart::Below(menu.1), HitStart::At(WindowId::MENU_BAR)] {
        assert_eq!(hit_test(&mut server, on_all, start), bar, "{start:?}");
    }
    assert_eq!(
        hit_test(&mut server, on_all, HitStart::Below(WindowId::MENU_BAR)),
        Some(hit(app.1, a.id, 60, 15))
    );
    // The start window itself is looked at, and what is in front of it is not.
    assert_eq!(
        found(&mut server, on_all, HitStart::At(menu.1)),
        Some(menu.1)
    );
    assert_eq!(found(&mut server, on_all, HitStart::At(app.1)), Some(app.1));
    assert_eq!(found(&mut server, on_all, HitStart::Below(app.1)), None);
    // Nothing is at the point.
    let nowhere = DesktopPoint::new(900, 700);
    assert_eq!(found(&mut server, nowhere, HitStart::Front), None);
    // An unknown window, and one that is not ordered in, start at the front.
    let _ = order(&mut server, app, OrderPlace::Out);
    for start in [HitStart::At(WindowId(9999)), HitStart::Below(app.1)] {
        assert_eq!(found(&mut server, on_all, start), Some(menu.1), "{start:?}");
    }
    // One that is ordered in and has not been drawn is not on screen, so nothing is found.
    let undrawn = create(&mut server, a, 10, 10);
    let _ = order(&mut server, undrawn, OrderPlace::Above);
    assert!(server.window(undrawn).unwrap().is_ordered_in());
    assert_eq!(found(&mut server, on_all, HitStart::At(undrawn.1)), None);
}

/// An app with a normal window and a menu that has been told to fade out over 236 ms.
fn fading_menu(on_order_out: bool) -> (Server, Client, WindowKey, WindowKey) {
    let mut server = server();
    let app = connect(&mut server, 10);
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
    let duration = PropertyValue::Real(0.236);
    let _ = set_property(&mut server, menu, "FadeDuration", duration);
    set_fade_on_order_out(&mut server, menu, on_order_out);
    (server, app, window, menu)
}

fn set_fade_on_order_out(server: &mut Server, window: WindowKey, fades: bool) {
    let _ = set_property(server, window, "FadeOnOrderOut", PropertyValue::Bool(fades));
}

/// Fade a window to an opacity. Returns whether the screen changed.
fn set_alpha(server: &mut Server, window: WindowKey, alpha: f32, duration: FadeTime) -> bool {
    let request = SetWindowListAlpha {
        wid: window.1,
        alpha,
        duration,
    };
    send_for(server, window, &request).redraw
}

/// No fade.
fn at_once() -> FadeTime {
    FadeTime::from_secs_f32(0.0)
}

const MS: Duration = Duration::from_millis(1);

#[test]
fn a_menu_ordered_out_with_the_fade_property_stays_drawn_but_gone_for_everything_else() {
    let (mut server, _, window, menu) = fading_menu(true);
    assert_eq!(server.window_at(DesktopPoint::new(150, 150)), Some(menu));
    let _ = order(&mut server, menu, OrderPlace::Out);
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
    let (mut server, _, _, menu) = fading_menu(true);
    let _ = order(&mut server, menu, OrderPlace::Out);
    let _ = server.tick(HostTime::new(1_000 * MS));
    let _ = server.tick(HostTime::new(1_000 * MS + 100 * MS));
    assert!(server.window(menu).unwrap().alpha() < 1.0);
    // The second order-out HIToolbox makes when its own timer ends.
    let _ = order(&mut server, menu, OrderPlace::Out);
    assert!(!server.fading() && !server.drawn_windows().any(|win| win.key() == menu));

    // An order-in cancels the fade, shows the window at full opacity and hits it again.
    let (mut server, _, _, menu) = fading_menu(true);
    let _ = order(&mut server, menu, OrderPlace::Out);
    let _ = server.tick(HostTime::new(1_000 * MS));
    let _ = server.tick(HostTime::new(1_000 * MS + 100 * MS));
    let _ = order(&mut server, menu, OrderPlace::Above);
    let shown = server.window(menu).unwrap();
    assert!(!shown.is_fading() && (shown.alpha() - 1.0).abs() < f32::EPSILON);
    assert!(server.visible_windows().any(|win| win.key() == menu));
    assert_eq!(server.window_at(DesktopPoint::new(150, 150)), Some(menu));

    // Without the property, or with it set back to false, there is no fade.
    let (mut server, _, _, menu) = fading_menu(false);
    let _ = order(&mut server, menu, OrderPlace::Out);
    assert!(!server.fading() && !server.drawn_windows().any(|win| win.key() == menu));
    let (mut server, _, _, menu) = fading_menu(true);
    set_fade_on_order_out(&mut server, menu, false);
    let _ = order(&mut server, menu, OrderPlace::Out);
    assert!(!server.fading());
}

#[test]
fn a_fade_goes_with_its_client() {
    let (mut server, app, _, menu) = fading_menu(true);
    let _ = order(&mut server, menu, OrderPlace::Out);
    assert!(server.fading());
    let _ = server.disconnect(app.id);
    assert!(!server.fading());
    assert!(server.window(menu).is_none());
}

#[test]
fn a_window_fades_to_its_alpha_and_back_from_it_when_ordered_out() {
    let (mut server, _, window, menu) = fading_menu(true);
    // 200 ms. The `f32` nearest to 0.2 is a little more, and the fade would not be over at that time.
    let fade = FadeTime::from_secs_f32(0.2_f32.next_down());
    let alpha = |server: &Server| server.window(menu).unwrap().alpha();
    assert!(set_alpha(&mut server, menu, 0.0, at_once()));
    assert!(!server.fading());
    assert!(!set_alpha(&mut server, menu, f32::NAN, at_once()));
    assert!(!set_alpha(
        &mut server,
        (Pid(10), WindowId(999)),
        0.5,
        at_once()
    ));
    let _ = set_alpha(&mut server, menu, 0.8, fade);
    assert!(server.fading() && server.tick(HostTime::new(1_000 * MS)));
    assert!(server.tick(HostTime::new(1_100 * MS)));
    assert!((alpha(&server) - 0.4).abs() < 1e-3);
    // Raising it does not end the fade, and it takes clicks all the while.
    let _ = order(&mut server, menu, OrderPlace::Above);
    assert!(server.fading());
    assert_eq!(server.window_at(DesktopPoint::new(150, 150)), Some(menu));
    assert!(server.tick(HostTime::new(1_200 * MS)));
    assert!(!server.fading() && (alpha(&server) - 0.8).abs() < 1e-6);
    // Ordered out it fades from there, and is as opaque as before when it is back.
    let _ = order(&mut server, menu, OrderPlace::Out);
    assert!(server.tick(HostTime::new(2_000 * MS)));
    assert!((alpha(&server) - 0.8).abs() < 1e-6);
    assert!(server.tick(HostTime::new(2_118 * MS)));
    assert!((alpha(&server) - 0.4).abs() < 1e-3);
    assert!(server.tick(HostTime::new(2_236 * MS)));
    assert!(!server.drawn_windows().any(|win| win.key() == menu));
    let _ = order(&mut server, menu, OrderPlace::Above);
    assert!((alpha(&server) - 0.8).abs() < 1e-6);
    // A window without the order-out fade goes at once, whatever its alpha was on the way to.
    let _ = set_alpha(&mut server, window, 0.5, fade);
    let _ = order(&mut server, window, OrderPlace::Out);
    assert!(!server.fading() && !server.drawn_windows().any(|win| win.key() == window));
}

#[test]
fn a_transform_changes_where_a_window_is_drawn_and_nothing_else() {
    let mut server = server();
    let app = connect(&mut server, 10);
    let bounds = rect(100, 100, 200, 100);
    let window = add_window(&mut server, app, "Window", WindowLevel::Normal, bounds);
    // Half the size about the centre: the inverse is twice the scale, less half of the size.
    let halved = Transform2D::new(2.0, 0.0, 0.0, 2.0, -100.0, -50.0);
    let transform = |server: &mut Server, window: WindowKey, transform| {
        let request = SetWindowTransform {
            placement: TransformPlacement(0x800_0000),
            options: 0,
            wid: window.1,
            transform,
        };
        send_for(server, window, &request).redraw
    };
    assert!(transform(&mut server, window, halved));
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
    let _ = move_to(&mut server, window, 110, 100);
    let win = server.window(window).unwrap();
    assert_eq!(win.picture(), rect(160, 125, 100, 50).to_f64());
    assert!(transform(&mut server, window, Transform2D::identity()));
    let win = server.window(window).unwrap();
    assert_eq!(win.picture(), win.rect().to_f64());
    assert!(!transform(&mut server, (Pid(10), WindowId(999)), halved));
}

#[test]
fn a_window_snaps_to_the_windows_that_can_be_seen_up_to_its_level_and_to_the_dock() {
    let mut server = server();
    let app = connect(&mut server, 10);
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
        let _ = set_alpha(&mut server, faint, alpha, at_once());
        assert_eq!(snapping(&server).contains(&faint_at), shown, "{alpha}");
    }
    assert_eq!(server.snapping_rects(WindowId(9999)), None);
    // The Dock is last: where its pixels are.
    let dock = connect(&mut server, 20);
    let dock_at = rect(0, 700, 1280, 100);
    let key = add_window_quietly(&mut server, dock, "Dock", WindowLevel::Dock, dock_at);
    let frame = vec![255; 1280 * 100 * 4];
    server.backings().staged.borrow_mut().insert(key, frame);
    flush(&mut server, key, 1280, 100);
    assert_eq!(server.dock_bounds(), dock_at);
    assert_eq!(snapping(&server).last(), Some(&dock_at));
    assert_eq!(snapping(&server).len(), 4);
}
