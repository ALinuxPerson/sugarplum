//! The menu bar: its owner, its events, and the status items on it.

use color::Rgba8;
use sugarplum_models::{
    ConnectionId, DesktopLength, DesktopPoint, DesktopSize, FrontOptions, MenuBarRecord, Pid,
    StatusItemFlags, StatusItemPriority, StatusItemRegistration, WindowId, WindowLevel,
    WindowPoint,
};
use sugarplum_windowserver_base::{Effects, Event, InputAction, InputEvent, Window, WindowKey};

use crate::support::{
    Client, Server, TRACKING_MASK, act, add_window, add_window_quietly, at, connect, create,
    events_to, flush, highlight_x, inputs, left, menu_bars, move_pointer, move_to, rect, release,
    request_front, server, set_background_mask, set_menu_bar, status_item,
};

fn x_of(server: &Server, item: WindowKey) -> i32 {
    server.window(item).unwrap().rect().origin.x
}

#[test]
fn status_slots_span_clients_and_resist_stale_flushes() {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let [a_item, b_item] = [a, b].map(|client| {
        let item = create(&mut server, client, 38, 24);
        let _ = status_item(&mut server, client, item);
        item
    });
    let _ = status_item(&mut server, a, a_item);
    assert_eq!(x_of(&server, a_item), 1242);
    assert_eq!(x_of(&server, b_item), 1204);
    let _ = act(&mut server, |server, fx| {
        server.resize_window(a_item, DesktopSize::new(48, 24), fx);
    });
    assert!(!flush(&mut server, a_item, 38, 24));
    assert_eq!(x_of(&server, a_item), 1232);
    assert_eq!(x_of(&server, b_item), 1194);
    let _ = release(&mut server, a_item);
    assert_eq!(x_of(&server, b_item), 1242);
    let _ = not_status_item(&mut server, b, b_item);
    // Out of the menu bar, the window can be moved again.
    let _ = move_to(&mut server, b_item, 5, 6);
    let moved = server.window(b_item).unwrap().rect();
    assert_eq!(moved.origin, DesktopPoint::new(5, 6));
}

#[test]
fn status_item_overlays_menu_without_taking_keyboard_focus() {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let (menu, normal) = (WindowLevel::MainMenu, WindowLevel::Normal);
    let inner = rect(100, 100, 200, 200);
    let normal = add_window(&mut server, a, "Normal", normal, inner);
    let image = add_window(&mut server, a, "Bar image", menu, rect(0, 0, 1280, 24));
    let _ = set_menu_bar(&mut server, a, menu_bars(image, None));
    let item = rect(1242, 0, 38, 24);
    add_window(&mut server, b, "Item", WindowLevel::Status, item);
    assert_eq!(server.active_pid(), Some(a.pid));
    assert_eq!(server.visible_windows().last().unwrap().pid(), Pid(20));
    assert_eq!(server.front_window(), Some(normal));
}

/// A regular app with a window and the bar image window it names.
fn app_with_bar(server: &mut Server, pid: u32) -> (Client, WindowKey) {
    let app = connect(server, pid);
    let bounds = rect(100, 100, 200, 200);
    add_window(server, app, "Window", WindowLevel::Normal, bounds);
    let image = add_window(
        server,
        app,
        "Bar",
        WindowLevel::MainMenu,
        rect(0, 0, 1280, 24),
    );
    (app, image)
}

#[test]
fn the_bar_shows_the_owners_record_and_only_its_own_messages_redraw() {
    let mut server = server();
    assert_eq!(server.menu_bar().rect, rect(0, 0, 1280, 24));
    assert_eq!(server.menu_bar().image, None);
    let (a, a_image) = app_with_bar(&mut server, 10);
    assert_eq!(server.active_pid(), Some(a.pid));
    assert!(set_menu_bar(&mut server, a, menu_bars(a_image, Some(130.0))).redraw);
    let view = server.menu_bar();
    assert_eq!(
        (view.image, highlight_x(&server)),
        (Some(a_image), Some(130.0))
    );
    assert_eq!(view.tint.map(Rgba8::to_u8_array), Some([0, 112, 245, 255]));
    // The same record again changes nothing on screen.
    assert!(!set_menu_bar(&mut server, a, menu_bars(a_image, Some(130.0))).redraw);
    assert!(set_menu_bar(&mut server, a, menu_bars(a_image, None)).redraw);
    assert_eq!(highlight_x(&server), None);

    // Each connection has its own record; a background app's message changes nothing shown.
    let (b, b_image) = app_with_bar(&mut server, 20);
    assert_eq!(server.active_pid(), Some(b.pid));
    assert!(set_menu_bar(&mut server, b, menu_bars(b_image, Some(216.0))).redraw);
    assert_eq!(server.menu_bar().image, Some(b_image));
    let fx = set_menu_bar(&mut server, a, menu_bars(a_image, Some(172.0)));
    assert!(!fx.redraw);
    assert_eq!(
        (server.menu_bar().image, highlight_x(&server)),
        (Some(b_image), Some(216.0))
    );
    // Its record was kept: the bar shows it as soon as the app is active.
    assert!(request_front(&mut server, b, a.pid, FrontOptions::empty()).redraw);
    assert_eq!(
        (server.menu_bar().image, highlight_x(&server)),
        (Some(a_image), Some(172.0))
    );
}

#[test]
fn a_launching_owner_without_a_record_keeps_the_previous_bar() {
    let mut server = server();
    let (a, a_image) = app_with_bar(&mut server, 10);
    let _ = set_menu_bar(&mut server, a, menu_bars(a_image, Some(130.0)));
    // B takes over at launch and has said nothing yet.
    let (b, b_image) = app_with_bar(&mut server, 20);
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(
        (server.menu_bar().image, highlight_x(&server)),
        (Some(a_image), Some(130.0))
    );
    // The previous bar goes when the window it shows does.
    let _ = release(&mut server, a_image);
    assert_eq!(server.menu_bar().image, None);
    assert_eq!(highlight_x(&server), None);
    // And the owner's first record replaces it.
    assert!(set_menu_bar(&mut server, b, menu_bars(b_image, None)).redraw);
    assert_eq!(server.menu_bar().image, Some(b_image));
}

#[test]
fn the_bar_goes_with_its_owner_and_the_next_activated_app_takes_over() {
    let mut server = server();
    let (a, a_image) = app_with_bar(&mut server, 10);
    let (b, b_image) = app_with_bar(&mut server, 20);
    let _ = set_menu_bar(&mut server, a, menu_bars(a_image, Some(130.0)));
    let _ = set_menu_bar(&mut server, b, menu_bars(b_image, Some(216.0)));
    assert_eq!(server.menu_bar().image, Some(b_image));
    let fx = server.disconnect(b.id);
    assert!(fx.redraw);
    assert_eq!(server.active_pid(), Some(a.pid));
    assert_eq!(
        (server.menu_bar().image, highlight_x(&server)),
        (Some(a_image), Some(130.0))
    );

    // With nothing regular left to activate, the bar has nothing to show.
    let fx = server.disconnect(a.id);
    assert!(fx.redraw);
    assert_eq!(server.menu_bar().image, None);
    assert_eq!(highlight_x(&server), None);
}

#[test]
fn bar_image_windows_are_not_drawn_as_windows() {
    let mut server = server();
    let (a, a_image) = app_with_bar(&mut server, 10);
    let inactive = add_window(
        &mut server,
        a,
        "Other",
        WindowLevel::Normal,
        rect(0, 0, 1280, 24),
    );
    let record = MenuBarRecord {
        image_window: a_image.1,
        inactive_image_window: inactive.1,
        ..MenuBarRecord::default()
    };
    let before: Vec<WindowKey> = server.drawn_windows().map(Window::key).collect();
    assert!(before.contains(&a_image) && before.contains(&inactive));
    let _ = set_menu_bar(&mut server, a, record);
    // A window that only has the title the old bar had is an ordinary window.
    let titled = add_window(
        &mut server,
        a,
        "Menubar",
        WindowLevel::MainMenu,
        rect(0, 0, 1280, 24),
    );
    let popup = add_window(
        &mut server,
        a,
        "Popup",
        WindowLevel::PopUpMenu,
        rect(10, 24, 100, 100),
    );
    let dock = add_window(
        &mut server,
        a,
        "Dock",
        WindowLevel::Dock,
        rect(0, 700, 1280, 100),
    );
    let drawn: Vec<WindowKey> = server.drawn_windows().map(Window::key).collect();
    for hidden in [a_image, inactive] {
        assert!(!drawn.contains(&hidden), "{hidden:?}");
        assert!(server.window(hidden).is_some());
    }
    assert!(drawn.contains(&titled));
    // The bar is drawn between the windows up to the Dock and those above its level.
    let below: Vec<WindowKey> = server.drawn_below_menu_bar().map(Window::key).collect();
    let above: Vec<WindowKey> = server.drawn_above_menu_bar().map(Window::key).collect();
    assert_eq!(below.last(), Some(&dock));
    assert_eq!(above, vec![titled, popup]);
    assert_eq!(drawn, [below, above].concat());
    // Only what a connection names in its own record is hidden: another app's window is not.
    // (Window numbers may repeat between apps, so b's window can have a's image number.)
    let (_, b_image) = app_with_bar(&mut server, 20);
    assert!(server.drawn_windows().any(|win| win.key() == b_image));
}

/// A bar owner with its image window named in its record.
fn bar_owner(server: &mut Server, pid: u32) -> (Client, WindowKey) {
    let (app, image) = app_with_bar(server, pid);
    let _ = set_menu_bar(server, app, menu_bars(image, None));
    (app, image)
}

fn bar_events(fx: &Effects) -> Vec<(ConnectionId, InputEvent)> {
    inputs(fx)
        .into_iter()
        .filter(|(_, event)| event.wid == WindowId::MENU_BAR)
        .collect()
}

#[test]
fn bar_presses_drags_and_releases_go_to_the_owner_for_the_bar() {
    let mut server = server();
    let (a, _) = bar_owner(&mut server, 10);
    let (b, _) = bar_owner(&mut server, 20);
    assert_eq!(server.active_pid(), Some(b.pid));
    let _ = move_pointer(&mut server, 500, 10, at(1));
    let press = server.input(left(true), at(2));
    let [(to, event)] = inputs(&press)[..] else {
        panic!("one event for the owner, got {:?}", inputs(&press));
    };
    assert_eq!(
        (to, event.wid, event.owner),
        (b.id, WindowId::MENU_BAR, b.id)
    );
    assert_eq!(event.position, DesktopPoint::new(500, 10));
    assert_eq!(event.window_position, WindowPoint::new(500, 10));
    assert!(matches!(
        event.action,
        InputAction::Button { down: true, .. }
    ));
    // A bar press moves no activation, and nobody else hears of it.
    assert_eq!(server.active_pid(), Some(b.pid));
    assert!(events_to(&press, a.id).is_empty());

    // The drag and the release stay with the bar, even off it and over another app's window.
    let drag = move_pointer(&mut server, 150, 150, at(3));
    let [(to, event)] = inputs(&drag)[..] else {
        panic!("one drag event");
    };
    assert_eq!(
        (to, event.wid, event.owner),
        (b.id, WindowId::MENU_BAR, b.id)
    );
    assert_eq!(event.window_position, WindowPoint::new(150, 150));
    let release = server.input(left(false), at(4));
    let [(to, event)] = inputs(&release)[..] else {
        panic!("one release");
    };
    assert_eq!((to, event.wid), (b.id, WindowId::MENU_BAR));
    assert!(matches!(
        event.action,
        InputAction::Button { down: false, .. }
    ));
}

#[test]
fn a_move_over_the_bar_goes_to_the_owner_unless_it_tracks_a_menu() {
    let mut server = server();
    let (a, _) = bar_owner(&mut server, 10);
    let moved = move_pointer(&mut server, 300, 12, at(1));
    let [(to, event)] = inputs(&moved)[..] else {
        panic!("one move");
    };
    assert_eq!(
        (to, event.wid, event.owner),
        (a.id, WindowId::MENU_BAR, a.id)
    );
    assert_eq!(event.window_position, WindowPoint::new(300, 12));
    assert_eq!(event.action, InputAction::Motion);
    // Off the bar the move is for the window there.
    let off = move_pointer(&mut server, 150, 150, at(2));
    assert_ne!(bar_events(&off), inputs(&off));

    // With a menu open and the whole-screen mask the app tracks, it is for the menu window.
    let menu = add_window(
        &mut server,
        a,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(600, 300, 100, 100),
    );
    let _ = set_background_mask(&mut server, a, TRACKING_MASK);
    let tracked = move_pointer(&mut server, 310, 12, at(3));
    let [event] = events_to(&tracked, a.id)[..] else {
        panic!("one move for the tracking app");
    };
    assert_eq!(event.wid, menu.1);
}

#[test]
fn a_status_item_or_menu_over_the_bar_gets_its_own_press() {
    let mut server = server();
    let (a, _) = bar_owner(&mut server, 10);
    let c = connect(&mut server, 30);
    let item = add_window(
        &mut server,
        c,
        "Item",
        WindowLevel::Status,
        rect(1242, 0, 38, 24),
    );
    let _ = status_item(&mut server, c, item);
    let menu = add_window(
        &mut server,
        a,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(100, 5, 100, 100),
    );
    let _ = move_pointer(&mut server, 1250, 10, at(1));
    let press = server.input(left(true), at(2));
    let [(to, event)] = inputs(&press)[..] else {
        panic!("one press");
    };
    assert_eq!((to, event.wid), (c.id, item.1));
    let _ = server.input(left(false), at(3));
    let _ = move_pointer(&mut server, 120, 10, at(4));
    let press = server.input(left(true), at(5));
    let [(to, event)] = inputs(&press)[..] else {
        panic!("one press");
    };
    assert_eq!(
        (to, event.wid, event.window_position),
        (a.id, menu.1, WindowPoint::new(20, 5))
    );
    let _ = server.input(left(false), at(6));
    // Windows at or below the Dock's level are under the bar.
    let d = connect(&mut server, 40);
    let dock = add_window(
        &mut server,
        d,
        "Dock",
        WindowLevel::Dock,
        rect(0, 0, 1280, 100),
    );
    assert!(server.window(dock).is_some());
    let _ = move_pointer(&mut server, 700, 10, at(7));
    let press = server.input(left(true), at(8));
    assert_eq!(bar_events(&press).len(), 1);
    assert!(events_to(&press, d.id).is_empty());
}

#[test]
fn a_bar_press_with_no_owner_is_dropped() {
    let mut server = server();
    let agent = connect(&mut server, 30);
    add_window_quietly(
        &mut server,
        agent,
        "Panel",
        WindowLevel::Normal,
        rect(0, 0, 400, 400),
    );
    let _ = move_pointer(&mut server, 10, 10, at(1));
    assert!(inputs(&server.input(left(true), at(2))).is_empty());
    assert!(inputs(&move_pointer(&mut server, 20, 10, at(3))).is_empty());
    assert!(inputs(&server.input(left(false), at(4))).is_empty());
}

#[test]
fn a_drag_on_the_bar_stays_with_the_connection_that_got_the_press() {
    let mut server = server();
    let (a, _) = bar_owner(&mut server, 10);
    let (b, _) = bar_owner(&mut server, 20);
    let _ = move_pointer(&mut server, 500, 10, at(1));
    assert_eq!(bar_events(&server.input(left(true), at(2)))[0].0, b.id);
    // The bar changes owner under the pointer.
    let _ = request_front(&mut server, a, a.pid, FrontOptions::empty());
    assert_eq!(server.active_pid(), Some(a.pid));
    let drag = move_pointer(&mut server, 520, 10, at(3));
    assert_eq!(
        inputs(&drag).iter().map(|e| e.0).collect::<Vec<_>>(),
        [b.id]
    );
    let release = server.input(left(false), at(4));
    assert_eq!(bar_events(&release)[0].0, b.id);
    assert!(events_to(&release, a.id).is_empty());
    // The next press is the new owner's.
    assert_eq!(bar_events(&server.input(left(true), at(5)))[0].0, a.id);
    let _ = server.input(left(false), at(6));

    // If the connection is gone, the rest of the drag is dropped.
    let _ = server.input(left(true), at(7));
    let _ = move_pointer(&mut server, 530, 10, at(8));
    let _ = server.disconnect(a.id);
    assert!(inputs(&move_pointer(&mut server, 540, 10, at(9))).is_empty());
    assert!(inputs(&server.input(left(false), at(10))).is_empty());
}

#[test]
fn image_windows_take_no_events_and_are_not_visible() {
    let mut server = server();
    let (a, image) = app_with_bar(&mut server, 10);
    // Before the app names it, it is an ordinary window and takes the press.
    assert_eq!(server.window_at(DesktopPoint::new(500, 10)), Some(image));
    let _ = set_menu_bar(&mut server, a, menu_bars(image, None));
    assert_eq!(server.window_at(DesktopPoint::new(500, 10)), None);
    assert!(server.visible_windows().all(|win| win.key() != image));
    assert!(server.drawn_windows().all(|win| win.key() != image));
    let _ = move_pointer(&mut server, 500, 10, at(1));
    let press = server.input(left(true), at(2));
    assert_eq!(bar_events(&press).len(), 1);
    assert_eq!(inputs(&press).len(), 1);
}

/// The items that were given a place, and their owners.
fn status_frames(fx: &Effects) -> Vec<(ConnectionId, WindowKey)> {
    fx.events
        .iter()
        .filter_map(|event| match *event {
            Event::StatusItemPlaced { key, owner, .. } => Some((owner, key)),
            _ => None,
        })
        .collect()
}

fn bar_space(image: WindowKey, space: i32) -> MenuBarRecord {
    MenuBarRecord {
        image_window: image.1,
        available_space: Some(DesktopLength::new(space)),
        ..MenuBarRecord::default()
    }
}

#[test]
fn status_items_that_do_not_fit_the_available_space_are_hidden_and_come_back() {
    let mut server = server();
    let (owner, image) = bar_owner(&mut server, 10);
    // Five items of 60 points, the first registered the rightmost.
    let items: Vec<(Client, WindowKey)> = (0..5)
        .map(|n| {
            let client = connect(&mut server, 100 + n);
            let item = add_window(
                &mut server,
                client,
                "Item",
                WindowLevel::Status,
                rect(0, 0, 60, 24),
            );
            let _ = status_item(&mut server, client, item);
            (client, item)
        })
        .collect();
    let shown = |server: &Server| -> Vec<bool> {
        items
            .iter()
            .map(|&(_, item)| server.visible_windows().any(|win| win.key() == item))
            .collect()
    };
    let x = |server: &Server| -> Vec<i32> {
        items.iter().map(|&(_, item)| x_of(server, item)).collect()
    };
    assert_eq!(shown(&server), [true; 5]);
    assert_eq!(x(&server), [1220, 1160, 1100, 1040, 980]);

    // Plenty of room: all stay where they are, and nobody is told.
    let fx = set_menu_bar(&mut server, owner, bar_space(image, 1000));
    assert!(status_frames(&fx).is_empty());
    assert_eq!(shown(&server), [true; 5]);

    // 200 points hold three. The leftmost two are hidden: not drawn, not hit, no frame.
    let fx = set_menu_bar(&mut server, owner, bar_space(image, 200));
    assert!(status_frames(&fx).is_empty());
    assert_eq!(shown(&server), [true, true, true, false, false]);
    assert!(server.drawn_windows().all(|win| win.key() != items[4].1));
    assert_eq!(server.window_at(DesktopPoint::new(1000, 10)), None);
    assert_eq!(&x(&server)[..3], [1220, 1160, 1100]);

    // Not even one fits.
    let _ = set_menu_bar(&mut server, owner, bar_space(image, 59));
    assert_eq!(shown(&server), [false; 5]);
    assert!(
        server
            .drawn_windows()
            .all(|win| items.iter().all(|&(_, item)| win.key() != item))
    );

    // Room again: every item is back and its owner is told its frame.
    let fx = set_menu_bar(&mut server, owner, bar_space(image, 1000));
    assert_eq!(shown(&server), [true; 5]);
    let frames = status_frames(&fx);
    assert_eq!(frames.len(), 5);
    for ((client, item), frame) in items.iter().zip(&frames) {
        assert_eq!(*frame, (client.id, *item));
    }
    assert_eq!(x(&server), [1220, 1160, 1100, 1040, 980]);

    // A value above the bar width is the bar width; without a value the whole bar is free.
    let _ = set_menu_bar(&mut server, owner, bar_space(image, 100_000));
    assert_eq!(shown(&server), [true; 5]);
    let _ = set_menu_bar(&mut server, owner, bar_space(image, 100));
    assert_eq!(shown(&server), [true, false, false, false, false]);
    let _ = set_menu_bar(&mut server, owner, menu_bars(image, None));
    let _ = set_menu_bar(
        &mut server,
        owner,
        MenuBarRecord {
            image_window: image.1,
            ..MenuBarRecord::default()
        },
    );
    assert_eq!(shown(&server), [true; 5]);
}

#[test]
fn status_layout_follows_the_owner_and_its_disconnect() {
    let mut server = server();
    let (a, a_image) = bar_owner(&mut server, 10);
    let c = connect(&mut server, 30);
    let item = add_window(
        &mut server,
        c,
        "Item",
        WindowLevel::Status,
        rect(0, 0, 60, 24),
    );
    let _ = status_item(&mut server, c, item);
    let _ = set_menu_bar(&mut server, a, bar_space(a_image, 0));
    let hidden = |server: &Server| server.visible_windows().all(|win| win.key() != item);
    assert!(hidden(&server));
    // The next app has no room limit: when it becomes the owner without a record the old one is kept.
    let (b, b_image) = app_with_bar(&mut server, 20);
    assert!(hidden(&server));
    let fx = set_menu_bar(&mut server, b, bar_space(b_image, 500));
    assert!(!hidden(&server));
    assert_eq!(status_frames(&fx).len(), 1);
    // Back to a, which leaves none; and its record going away shows the item again.
    let _ = request_front(&mut server, a, a.pid, FrontOptions::empty());
    assert!(hidden(&server));
    let fx = server.disconnect(a.id);
    assert!(fx.redraw);
    assert!(!hidden(&server));
}

/// A connection with a window of 60 points that is not in the bar yet.
fn item_window(server: &mut Server, pid: u32) -> (Client, WindowKey) {
    let client = connect(server, pid);
    let bounds = rect(0, 0, 60, 24);
    let item = add_window(server, client, "Item", WindowLevel::Status, bounds);
    (client, item)
}

fn register(
    server: &mut Server,
    (client, item): (Client, WindowKey),
    registration: StatusItemRegistration,
) -> Effects {
    act(server, |server, fx| {
        server.register_status_item(client.id, item, registration, fx);
    })
}

/// The items that were shown or hidden, and how many items were given a place before each.
fn shown_reports(fx: &Effects) -> Vec<(usize, WindowKey, ConnectionId, bool)> {
    let mut placed = 0;
    let mut reports = Vec::new();
    for event in &fx.events {
        match *event {
            Event::StatusItemPlaced { .. } => placed += 1,
            Event::StatusItemShown { key, owner, shown } => {
                reports.push((placed, key, owner, shown));
            }
            _ => {}
        }
    }
    reports
}

/// Take an item out of the bar.
fn not_status_item(server: &mut Server, client: Client, item: WindowKey) -> Effects {
    act(server, |server, fx| {
        server.unregister_status_item(client.id, item, fx);
    })
}

#[test]
fn items_with_and_without_a_registration_of_their_own_share_the_bar() {
    let mut server = server();
    let plain = item_window(&mut server, 10);
    let _ = status_item(&mut server, plain.0, plain.1);
    let placed = item_window(&mut server, 20);
    let high = item_window(&mut server, 30);
    let indexed = StatusItemRegistration {
        index: Some(5),
        ..StatusItemRegistration::default()
    };
    let first = StatusItemRegistration {
        priority: StatusItemPriority(2000),
        ..StatusItemRegistration::default()
    };
    let x = |server: &Server| [plain, placed, high].map(|(_, item)| x_of(server, item));
    // An item with an index goes in before those without one.
    let fx = register(&mut server, placed, indexed);
    assert!(fx.redraw);
    assert_eq!(x(&server)[..2], [1160, 1220]);
    let told: Vec<_> = status_frames(&fx).iter().map(|&(to, _)| to).collect();
    assert_eq!(told, [placed.0.id, plain.0.id]);
    // A higher priority is further right than both.
    let _ = register(&mut server, high, first);
    assert_eq!(x(&server), [1100, 1160, 1220]);
    assert_eq!(server.status_item(placed.1), Some(indexed));
    assert_eq!(
        server.window(placed.1).unwrap().level(),
        WindowLevel::Status
    );

    // The same registration again says nothing to anybody.
    assert!(status_frames(&register(&mut server, placed, indexed)).is_empty());

    // Another priority is refused, and so is a window of another connection.
    let fx = register(&mut server, placed, first);
    assert!(!fx.redraw && fx.events.is_empty());
    let fx = register(&mut server, (plain.0, placed.1), first);
    assert!(!fx.redraw && fx.events.is_empty());
    assert_eq!(server.status_item(placed.1), Some(indexed));

    // Only its connection takes an item out, once.
    assert!(!not_status_item(&mut server, plain.0, high.1).redraw);
    assert!(not_status_item(&mut server, high.0, high.1).redraw);
    assert!(!not_status_item(&mut server, high.0, high.1).redraw);
    assert_eq!(x(&server)[..2], [1160, 1220]);
    assert_eq!(server.status_item(high.1), None);
    assert!(server.visible_windows().all(|win| win.key() != high.1));
}

#[test]
fn an_item_that_is_shown_or_hidden_is_reported_before_its_frame_unless_it_asked_not_to_be() {
    let mut server = server();
    let (owner, image) = bar_owner(&mut server, 10);
    let loud = item_window(&mut server, 20);
    let quiet = item_window(&mut server, 30);
    let plain = item_window(&mut server, 40);
    let report =
        |(client, item): (Client, WindowKey), position, shown| (position, item, client.id, shown);

    let fx = register(&mut server, loud, StatusItemRegistration::default());
    assert_eq!(shown_reports(&fx), [report(loud, 0, true)]);
    assert_eq!(status_frames(&fx).len(), 1);
    let unreported = StatusItemRegistration {
        flags: StatusItemFlags::UNREPORTED,
        ..StatusItemRegistration::default()
    };
    let fx = register(&mut server, quiet, unreported);
    assert_eq!(shown_reports(&fx), []);
    assert_eq!(status_frames(&fx).len(), 1);
    let fx = status_item(&mut server, plain.0, plain.1);
    assert_eq!(shown_reports(&fx), [report(plain, 0, true)]);

    // Room for none: no message says so, only the reports.
    let fx = set_menu_bar(&mut server, owner, bar_space(image, 0));
    assert_eq!(
        shown_reports(&fx),
        [report(loud, 0, false), report(plain, 0, false)]
    );
    assert!(status_frames(&fx).is_empty());
    let fx = set_menu_bar(&mut server, owner, bar_space(image, 0));
    assert_eq!(shown_reports(&fx), []);

    // All come back, each report before the frame of its item.
    let fx = set_menu_bar(&mut server, owner, bar_space(image, 1000));
    assert_eq!(
        shown_reports(&fx),
        [report(loud, 0, true), report(plain, 2, true)]
    );
    assert_eq!(status_frames(&fx).len(), 3);

    // An item that does not fit when it registers was never shown, so nothing is reported.
    let _ = set_menu_bar(&mut server, owner, bar_space(image, 180));
    let late = item_window(&mut server, 50);
    let fx = register(&mut server, late, StatusItemRegistration::default());
    assert_eq!(shown_reports(&fx), []);
    assert!(status_frames(&fx).is_empty());
}
