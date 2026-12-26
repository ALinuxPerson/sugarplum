//! Events a client asks for with a background shape or mask, wherever the pointer is.

use sugarplum_models::{
    ConnectionId, DesktopPoint, DesktopRect, EventMask, MouseButton, WindowId, WindowLevel,
    WindowPoint,
};
use sugarplum_windowserver_base::Input;

use crate::support::{
    InputAction, Outcome, Shape, TRACKING_MASK, add_window, at, connect, events_to, inputs, left,
    move_pointer, rect, server, set_background, set_background_mask,
};

/// The mask of an app that asks only for the pointer entering and leaving its shape.
const CROSSINGS: EventMask = EventMask::MOUSE_ENTERED.union(EventMask::MOUSE_EXITED);

fn actions(fx: &Outcome, to: ConnectionId) -> Vec<(InputAction, WindowId)> {
    inputs(fx)
        .into_iter()
        .filter(|&(recipient, _)| recipient == to)
        .map(|(_, event)| (event.action, event.wid))
        .collect()
}

#[test]
fn background_shapes_send_entered_and_exited_as_the_pointer_crosses() {
    let mut server = server();
    let app = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(500, 500));
    let hot = rect(200, 0, 50, 50);
    let _ = set_background(&mut server, app, CROSSINGS, Some(Shape::Rect(hot)));

    let entered = move_pointer(&mut server, 210, 10, at(1));
    assert_eq!(
        actions(&entered, app.id),
        [(InputAction::Entered, WindowId::NONE)]
    );
    // Moving inside is not asked for by this mask.
    assert!(inputs(&move_pointer(&mut server, 220, 10, at(2))).is_empty());
    let exited = move_pointer(&mut server, 500, 500, at(3));
    assert_eq!(
        actions(&exited, app.id),
        [(InputAction::Exited, WindowId::NONE)]
    );
    assert!(inputs(&move_pointer(&mut server, 501, 500, at(4))).is_empty());
}

#[test]
fn background_masks_choose_the_events_delivered() {
    let mut server = server();
    let app = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(500, 500));
    let hot = rect(200, 0, 50, 50);
    // Only moves and left button presses.
    let _ = set_background(
        &mut server,
        app,
        EventMask::MOUSE_MOVED | EventMask::LEFT_MOUSE_DOWN,
        Some(Shape::Rect(hot)),
    );
    assert!(!inputs(&move_pointer(&mut server, 210, 10, at(1))).is_empty());
    let moved = move_pointer(&mut server, 211, 10, at(2));
    assert_eq!(
        actions(&moved, app.id),
        [(InputAction::Motion, WindowId::NONE)]
    );
    let press = |button, down| Input::Button { code: button, down };
    let down = server.input(press(MouseButton::Left.evdev(), true), at(3));
    assert!(matches!(
        actions(&down, app.id)[..],
        [(
            InputAction::Button {
                button: MouseButton::Left,
                down: true
            },
            _
        )]
    ));
    // The release and a right press are not in the mask.
    assert!(inputs(&server.input(press(MouseButton::Left.evdev(), false), at(4))).is_empty());
    assert!(inputs(&server.input(press(MouseButton::Right.evdev(), true), at(5))).is_empty());
    let _ = server.input(press(MouseButton::Right.evdev(), false), at(6));
    // Outside the shape nothing is sent.
    assert!(inputs(&move_pointer(&mut server, 500, 500, at(7))).is_empty());
}

#[test]
fn a_background_release_reaches_the_app_that_got_the_press_after_the_pointer_left() {
    let mut server = server();
    let app = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(500, 500));
    let hot = rect(200, 0, 50, 50);
    // Left presses and releases.
    let _ = set_background(
        &mut server,
        app,
        EventMask::LEFT_MOUSE_DOWN | EventMask::LEFT_MOUSE_UP,
        Some(Shape::Rect(hot)),
    );
    let _ = move_pointer(&mut server, 210, 10, at(1));
    let press = |down| Input::Button {
        code: MouseButton::Left.evdev(),
        down,
    };
    let down = server.input(press(true), at(2));
    assert_eq!(actions(&down, app.id).len(), 1);
    let _ = move_pointer(&mut server, 500, 500, at(3));
    let up = server.input(press(false), at(4));
    assert!(matches!(
        actions(&up, app.id)[..],
        [(
            InputAction::Button {
                button: MouseButton::Left,
                down: false
            },
            _
        )]
    ));
    // A later release with no press sent is not delivered.
    assert!(inputs(&server.input(press(false), at(5))).is_empty());
}

#[test]
fn a_window_owner_gets_each_event_once() {
    let mut server = server();
    let app = connect(&mut server, 10);
    let key = add_window(
        &mut server,
        app,
        "Dock",
        WindowLevel::Normal,
        rect(200, 100, 100, 100),
    );
    server.place_pointer(DesktopPoint::new(500, 500));
    let _ = set_background(
        &mut server,
        app,
        CROSSINGS | EventMask::MOUSE_MOVED,
        Some(Shape::Rect(rect(200, 100, 100, 100))),
    );
    let entered = move_pointer(&mut server, 210, 110, at(1));
    assert_eq!(
        actions(&entered, app.id),
        [(InputAction::Entered, key.1), (InputAction::Motion, key.1)]
    );
    let moved = move_pointer(&mut server, 220, 110, at(2));
    assert_eq!(actions(&moved, app.id), [(InputAction::Motion, key.1)]);
}

#[test]
fn a_mask_alone_keeps_the_shape() {
    let mut server = server();
    let app = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(500, 500));
    let hot = rect(200, 0, 50, 50);
    let _ = set_background(&mut server, app, CROSSINGS, Some(Shape::Rect(hot)));
    let _ = set_background_mask(&mut server, app, CROSSINGS | EventMask::MOUSE_MOVED);
    let entered = move_pointer(&mut server, 210, 10, at(1));
    assert_eq!(
        actions(&entered, app.id),
        [
            (InputAction::Entered, WindowId::NONE),
            (InputAction::Motion, WindowId::NONE)
        ]
    );
}

#[test]
fn an_app_with_no_shape_gets_the_events_of_the_whole_screen_and_one_with_an_empty_shape_none() {
    let mut server = server();
    let app = connect(&mut server, 10);
    let mut set = |region| {
        let _ = set_background(&mut server, app, EventMask::MOUSE_MOVED, region);
        [(210, 10), (500, 500)]
            .map(|(x, y)| !inputs(&move_pointer(&mut server, x, y, at(1))).is_empty())
    };
    let hot = Shape::Rect(rect(200, 0, 50, 50));
    // No shape yet, a shape, none again, and one with nothing in it.
    assert_eq!(set(None), [true, true]);
    assert_eq!(set(Some(hot)), [true, false]);
    assert_eq!(set(None), [true, false]);
    assert_eq!(set(Some(Shape::Null)), [true, true]);
    assert_eq!(set(Some(Shape::Rect(DesktopRect::default()))), [false; 2]);
    assert_eq!(set(None), [false; 2]);
}

#[test]
fn a_zero_mask_silences_an_app_and_the_next_mask_has_its_shape() {
    let mut server = server();
    let app = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(500, 500));
    let mask = CROSSINGS | EventMask::MOUSE_MOVED;
    let _ = set_background(
        &mut server,
        app,
        mask,
        Some(Shape::Rect(rect(200, 0, 50, 50))),
    );
    assert_eq!(inputs(&move_pointer(&mut server, 210, 10, at(1))).len(), 2);

    assert!(inputs(&set_background_mask(&mut server, app, EventMask::empty())).is_empty());
    for (x, y) in [(500, 500), (210, 10), (211, 10)] {
        assert!(inputs(&move_pointer(&mut server, x, y, at(2))).is_empty());
        assert!(inputs(&server.input(left(true), at(3))).is_empty());
        assert!(inputs(&server.input(left(false), at(4))).is_empty());
    }
    // The pointer is in the shape, which the app has not been told since it asked for nothing.
    let again = set_background_mask(&mut server, app, mask);
    assert_eq!(
        actions(&again, app.id),
        [(InputAction::Entered, WindowId::NONE)]
    );
    let exited = move_pointer(&mut server, 500, 500, at(5));
    assert_eq!(
        actions(&exited, app.id),
        [(InputAction::Exited, WindowId::NONE)]
    );
    assert!(inputs(&move_pointer(&mut server, 501, 500, at(6))).is_empty());
}

#[test]
fn a_shape_set_under_the_pointer_enters_at_once_and_zero_clears() {
    let mut server = server();
    let app = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(210, 10));
    let hot = rect(200, 0, 50, 50);
    let set = set_background(&mut server, app, CROSSINGS, Some(Shape::Rect(hot)));
    assert_eq!(
        actions(&set, app.id),
        [(InputAction::Entered, WindowId::NONE)]
    );
    // Setting the same shape again is not a new crossing.
    assert!(
        inputs(&set_background(
            &mut server,
            app,
            CROSSINGS,
            Some(Shape::Rect(hot))
        ))
        .is_empty()
    );
    assert!(
        inputs(&set_background(
            &mut server,
            app,
            EventMask::empty(),
            Some(Shape::Rect(DesktopRect::default()))
        ))
        .is_empty()
    );
    assert!(inputs(&move_pointer(&mut server, 500, 500, at(1))).is_empty());
    assert!(inputs(&move_pointer(&mut server, 210, 10, at(2))).is_empty());
}

#[test]
fn background_shapes_go_when_the_client_disconnects() {
    let mut server = server();
    let app = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(500, 500));
    let _ = set_background(
        &mut server,
        app,
        CROSSINGS,
        Some(Shape::Rect(rect(200, 0, 50, 50))),
    );
    let _ = server.disconnect(app.id);
    assert!(inputs(&move_pointer(&mut server, 210, 10, at(1))).is_empty());
}

#[test]
fn a_mask_without_a_shape_sends_presses_over_other_apps_windows_with_that_window() {
    let mut server = server();
    let tracker = connect(&mut server, 10);
    let other = connect(&mut server, 20);
    let window = add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(200, 100, 300, 300),
    );
    let _ = move_pointer(&mut server, 900, 700, at(1));
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);

    let _ = move_pointer(&mut server, 250, 150, at(2));
    let press = server.input(left(true), at(3));
    let [event] = events_to(&press, tracker.id)[..] else {
        panic!("one event for the tracking app");
    };
    assert!(matches!(
        event.action,
        InputAction::Button { down: true, .. }
    ));
    assert_eq!((event.wid, event.owner), (window.1, other.id));
    assert_eq!(event.position, DesktopPoint::new(250, 150));
    assert_eq!(event.window_position, WindowPoint::new(50, 50));
    // The window's owner still gets its own press, for the same window.
    let [own] = events_to(&press, other.id)[..] else {
        panic!("one event for the owner");
    };
    assert_eq!((own.wid, own.owner), (window.1, other.id));
    assert_eq!(own.window_position, WindowPoint::new(50, 50));

    // The release follows, tagged with the same window, after the pointer moved elsewhere.
    let _ = move_pointer(&mut server, 900, 700, at(4));
    let release = server.input(left(false), at(5));
    let [event] = events_to(&release, tracker.id)[..] else {
        panic!("one release for the tracking app");
    };
    assert!(matches!(
        event.action,
        InputAction::Button { down: false, .. }
    ));
    assert_eq!((event.wid, event.owner), (window.1, other.id));
    assert_eq!(events_to(&release, other.id).len(), 1);
}

#[test]
fn a_mask_without_a_shape_sends_presses_over_a_desktop_window_with_that_window() {
    let mut server = server();
    let tracker = connect(&mut server, 10);
    let finder = connect(&mut server, 20);
    let desktop = add_window(
        &mut server,
        finder,
        "Desktop",
        WindowLevel::Desktop,
        rect(0, 0, 1280, 800),
    );
    let _ = move_pointer(&mut server, 600, 500, at(1));
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);
    let press = server.input(left(true), at(2));
    let [event] = events_to(&press, tracker.id)[..] else {
        panic!("one event for the tracking app");
    };
    assert_eq!((event.wid, event.owner), (desktop.1, finder.id));
    assert_eq!(event.window_position, WindowPoint::new(600, 500));
    assert_eq!(events_to(&press, finder.id).len(), 1);
}

#[test]
fn a_press_no_window_receives_is_for_no_window() {
    let mut server = server();
    let tracker = connect(&mut server, 10);
    let _ = move_pointer(&mut server, 600, 500, at(1));
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);
    let press = server.input(left(true), at(2));
    let [event] = events_to(&press, tracker.id)[..] else {
        panic!("one event for the tracking app");
    };
    assert_eq!(
        (event.wid, event.owner),
        (WindowId::NONE, ConnectionId::default())
    );
}

#[test]
fn a_mask_without_a_shape_sends_moves_for_the_open_menu_window() {
    let mut server = server();
    let tracker = connect(&mut server, 10);
    let other = connect(&mut server, 20);
    let _ = add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(200, 100, 300, 300),
    );
    let menu = add_window(
        &mut server,
        tracker,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(600, 300, 100, 100),
    );
    let _ = move_pointer(&mut server, 900, 700, at(1));
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);

    // Over another app's window and over the empty desktop, moves are for the menu window.
    for (time, (x, y)) in [(at(2), (250, 150)), (at(3), (900, 700))] {
        let moved = move_pointer(&mut server, x, y, time);
        let [event] = events_to(&moved, tracker.id)[..] else {
            panic!("one move for the tracking app at {x},{y}");
        };
        assert_eq!(event.action, InputAction::Motion);
        assert_eq!((event.wid, event.owner), (menu.1, tracker.id));
        assert_eq!(event.window_position, WindowPoint::new(x - 600, y - 300));
    }
    // Over its own window it gets only the move that window receives.
    let own = move_pointer(&mut server, 650, 350, at(4));
    assert_eq!(events_to(&own, tracker.id).len(), 1);

    // A drag from another window's press is still sent for the menu window.
    let _ = move_pointer(&mut server, 250, 150, at(5));
    let _ = server.input(left(true), at(6));
    let drag = move_pointer(&mut server, 900, 700, at(7));
    let [event] = events_to(&drag, tracker.id)[..] else {
        panic!("one drag for the tracking app");
    };
    assert_eq!(event.wid, menu.1);
    let _ = server.input(left(false), at(8));

    // Clearing the mask stops all of it.
    let _ = set_background_mask(&mut server, tracker, EventMask::empty());
    assert!(events_to(&move_pointer(&mut server, 250, 150, at(9)), tracker.id).is_empty());
    assert!(events_to(&server.input(left(true), at(10)), tracker.id).is_empty());
    let _ = server.input(left(false), at(11));
    assert!(events_to(&move_pointer(&mut server, 900, 700, at(12)), tracker.id).is_empty());
}

#[test]
fn a_shape_set_after_a_shapeless_mask_replaces_the_whole_screen() {
    let mut server = server();
    let tracker = connect(&mut server, 10);
    let other = connect(&mut server, 20);
    let _ = add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(200, 100, 300, 300),
    );
    let menu = add_window(
        &mut server,
        tracker,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(600, 300, 100, 100),
    );
    let _ = move_pointer(&mut server, 900, 700, at(1));
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);
    let _ = set_background(
        &mut server,
        tracker,
        TRACKING_MASK,
        Some(Shape::Rect(rect(0, 100, 50, 50))),
    );

    // Outside the rectangle nothing is sent, and a mask alone keeps it.
    assert!(events_to(&move_pointer(&mut server, 250, 150, at(2)), tracker.id).is_empty());
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);
    assert!(events_to(&server.input(left(true), at(3)), tracker.id).is_empty());
    let _ = server.input(left(false), at(4));
    // Inside it moves are for the window under the pointer, not the menu window.
    let _ = move_pointer(&mut server, 900, 700, at(5));
    let inside = move_pointer(&mut server, 10, 110, at(6));
    let [event] = events_to(&inside, tracker.id)[..] else {
        panic!("one move for the tracking app");
    };
    assert_eq!(
        (event.wid, event.owner),
        (WindowId::NONE, ConnectionId::default())
    );
    assert_ne!(event.wid, menu.1);
}

#[test]
fn a_rectangle_shape_tags_moves_with_the_window_under_the_pointer() {
    let mut server = server();
    let dock = connect(&mut server, 10);
    let other = connect(&mut server, 20);
    let window = add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(200, 100, 300, 300),
    );
    let _ = move_pointer(&mut server, 900, 700, at(1));
    let _ = set_background(
        &mut server,
        dock,
        EventMask::MOUSE_MOVED,
        Some(Shape::Rect(rect(200, 100, 100, 100))),
    );
    let moved = move_pointer(&mut server, 250, 150, at(2));
    let [event] = events_to(&moved, dock.id)[..] else {
        panic!("one move for the Dock");
    };
    assert_eq!((event.wid, event.owner), (window.1, other.id));
    assert_eq!(event.window_position, WindowPoint::new(50, 50));
}
