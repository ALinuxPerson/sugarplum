//! Where the pointer's and the keyboard's events go, and the input state every client reads.

use sugarplum_models::{
    ConnectionId, DesktopPoint, DesktopSize, DisplayScale, EvdevCode, EventMask, FrontOptions,
    Modifiers, MouseButton, MouseButtons, OrderPlace, Seq, WindowId, WindowLevel, WindowPoint,
    XkbKeycode,
};
use sugarplum_protocol::{ClientMessage, Header, InputAction, PointerState, ServerMessage};
use sugarplum_windowserver_base::{Config, Effects, Hotkey, Input};

use crate::support::{
    Memory, Server, TRACKING_MASK, add_window, at, connect, events_to, exchange, inputs, key_event,
    left, menu_bars, move_pointer, open, order, rect, request_front, run, send, server,
    set_background_mask, two_apps,
};

#[test]
fn clients_share_pointer_position_and_buttons_without_a_window() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let pointer = |server: &mut Server, client| -> PointerState {
        exchange(server, client, ClientMessage::PointerState)
            .body()
            .expect("pointer state")
    };
    let button = |button: MouseButton, down| Input::Button {
        code: button.evdev(),
        down,
    };
    server.place_pointer(DesktopPoint::new(640, 400));
    assert!(
        server
            .input(Input::Motion(DesktopPoint::new(150, 200)), at(1_000))
            .moved
    );
    let first = pointer(&mut server, a);
    assert_eq!(first.position, DesktopPoint::new(150, 200));
    assert_eq!(first.input.timestamp, at(1_000));
    let _ = server.input(button(MouseButton::Right, true), at(1_001));
    let _ = server.input(button(MouseButton::Center, true), at(1_002));
    let _ = server.input(button(MouseButton::Right, false), at(1_003));
    for client in [a, b] {
        let reply = pointer(&mut server, client);
        assert_eq!(reply.position, DesktopPoint::new(150, 200));
        assert_eq!(reply.input.timestamp, at(1_003));
        assert!(reply.input.is_pressed(MouseButton::Center));
        assert!(!reply.input.is_pressed(MouseButton::Right));
    }
    let _ = server.input(Input::ReleaseAll, at(1_004));
    assert_eq!(pointer(&mut server, b).input.buttons, MouseButtons::empty());
}

#[test]
fn input_goes_to_the_clicked_window_and_is_released_there() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    add_window(&mut server, a, "A", normal, rect(0, 100, 100, 100));
    add_window(&mut server, b, "B", normal, rect(200, 100, 100, 100));
    let left = |down| Input::Button {
        code: MouseButton::Left.evdev(),
        down,
    };
    let _ = server.input(Input::Motion(DesktopPoint::new(10, 110)), at(1));
    let press = server.input(left(true), at(2));
    // The click activates at the release, not the press.
    assert!(!press.redraw);
    assert_eq!(server.active_pid(), Some(b.pid));
    // Dragging onto the other window still reports to the first.
    let drag = server.input(Input::Motion(DesktopPoint::new(210, 110)), at(3));
    assert_eq!(inputs(&drag)[0].0, a.id);
    let release = server.input(left(false), at(4));
    assert!(release.redraw);
    assert_eq!(server.active_pid(), Some(a.pid));

    // Keys go to the active app, the one clicked last, wherever the pointer is. They carry no window.
    let shift = Input::Key {
        code: XkbKeycode::from(EvdevCode(42)),
        down: true,
    };
    let typed = server.input(shift, at(5));
    let [(to, event)] = inputs(&typed)[..] else {
        panic!("expected one event");
    };
    assert_eq!((to, event.wid), (a.id, WindowId::NONE));

    let released = server.input(Input::ReleaseAll, at(6));
    let [(to, event)] = inputs(&released)[..] else {
        panic!("expected one release");
    };
    assert_eq!(to, a.id);
    assert!(matches!(event.action, InputAction::Key { down: false, .. }));
    assert!(event.modifiers.is_empty());
    assert!(inputs(&server.input(Input::ReleaseAll, at(7))).is_empty());
}

#[test]
fn hotkeys_are_reported_and_never_forwarded() {
    let config = Config {
        desktop: DesktopSize::new(1280, 800),
        scale: DisplayScale::new(1),
        keyboard_layout: "us".to_string(),
        hotkeys: true,
    };
    let mut server = Server::new(config, Memory::default());
    let (a, _) = connect(&mut server, 10);
    let bounds = rect(0, 0, 9, 9);
    add_window(&mut server, a, "A", WindowLevel::Normal, bounds);
    let press = |server: &mut Server, evdev, down| {
        let code = XkbKeycode::from(EvdevCode(evdev));
        server.input(Input::Key { code, down }, at(1))
    };
    assert_eq!(inputs(&press(&mut server, 29, true)).len(), 1); // Ctrl
    assert_eq!(inputs(&press(&mut server, 56, true)).len(), 1); // Alt
    let hotkey = press(&mut server, 59, true); // F1
    assert_eq!(hotkey.hotkey, Some(Hotkey::VtSwitch(1)));
    assert!(inputs(&hotkey).is_empty());
    assert!(inputs(&press(&mut server, 59, false)).is_empty());
    // Only the forwarded Ctrl and Alt need releasing.
    assert_eq!(inputs(&server.input(Input::ReleaseAll, at(2))).len(), 2);
}

#[test]
fn every_client_reads_the_same_buttons_and_modifiers() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    add_window(
        &mut server,
        a,
        "A",
        WindowLevel::Normal,
        rect(0, 0, 100, 100),
    );
    let pointer = |server: &mut Server, client| -> PointerState {
        exchange(server, client, ClientMessage::PointerState)
            .body()
            .expect("pointer state")
    };
    let key = |evdev: u32, down| Input::Key {
        code: XkbKeycode::from(EvdevCode(evdev)),
        down,
    };
    let (shift, caps) = (42, 58);
    let _ = server.input(Input::Motion(DesktopPoint::new(10, 10)), at(1));
    assert_eq!(pointer(&mut server, b).modifiers, Modifiers::empty());
    let _ = server.input(key(shift, true), at(2));
    let _ = server.input(key(caps, true), at(3));
    let _ = server.input(key(caps, false), at(4));
    let _ = server.input(left(true), at(5));
    for client in [a, b] {
        let reply = pointer(&mut server, client);
        assert_eq!(
            reply.modifiers,
            Modifiers::LEFT_SHIFT | Modifiers::CAPS_LOCK
        );
        assert!(reply.input.is_pressed(MouseButton::Left));
    }
    // Releasing clears the held shift and button; Caps Lock stays on until toggled again.
    let _ = server.input(left(false), at(6));
    let _ = server.input(key(shift, false), at(7));
    for client in [a, b] {
        let reply = pointer(&mut server, client);
        assert_eq!(reply.modifiers, Modifiers::CAPS_LOCK);
        assert_eq!(reply.input.buttons, MouseButtons::empty());
    }
    let _ = server.input(key(caps, true), at(8));
    let _ = server.input(key(caps, false), at(9));
    assert_eq!(pointer(&mut server, a).modifiers, Modifiers::empty());
}

#[test]
fn the_active_app_gets_keys_with_only_a_menu_bar_desktop_or_pop_up_window() {
    let mut server = server();
    let (finder, _) = connect(&mut server, 10);
    let (other, _) = connect(&mut server, 20);
    add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(0, 0, 300, 300),
    );
    add_window(
        &mut server,
        finder,
        "Desktop",
        WindowLevel::DesktopIcon,
        rect(0, 0, 1280, 800),
    );
    let image = add_window(
        &mut server,
        finder,
        "Bar image",
        WindowLevel::MainMenu,
        rect(0, 0, 1280, 24),
    );
    let _ = send(&mut server, finder, menu_bars(image, None));
    let menu = add_window(
        &mut server,
        finder,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(500, 400, 80, 80),
    );
    let _ = send(
        &mut server,
        finder,
        request_front(finder.pid, FrontOptions::empty()),
    );
    assert_eq!(server.active_pid(), Some(finder.pid));
    let pressed = server.input(key_event(1, true), at(1));
    let [(to, event)] = inputs(&pressed)[..] else {
        panic!("one key event");
    };
    assert_eq!((to, event.wid), (finder.id, WindowId::NONE));
    // Nothing moves activation, and the release reaches the same app.
    assert_eq!(server.active_pid(), Some(finder.pid));
    let released = server.input(key_event(1, false), at(2));
    assert_eq!(
        inputs(&released)
            .iter()
            .map(|&(to, _)| to)
            .collect::<Vec<_>>(),
        [finder.id]
    );
    // Even with the menu gone.
    let _ = run(&mut server, order(finder, menu, OrderPlace::Out));
    assert_eq!(
        inputs(&server.input(key_event(1, true), at(3)))[0].0,
        finder.id
    );
}

#[test]
fn keys_never_go_to_an_inactive_app_and_a_release_follows_the_press() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    add_window(&mut server, a, "A", normal, rect(0, 100, 100, 100));
    add_window(&mut server, b, "B", normal, rect(200, 100, 100, 100));
    assert_eq!(server.active_pid(), Some(b.pid));
    let down = server.input(key_event(30, true), at(1));
    assert_eq!(
        inputs(&down).iter().map(|&(to, _)| to).collect::<Vec<_>>(),
        [b.id]
    );
    // The user clicks A before letting go: the release still reaches B.
    let _ = server.input(Input::Motion(DesktopPoint::new(10, 110)), at(2));
    let _ = server.input(left(true), at(3));
    let _ = server.input(left(false), at(4));
    assert_eq!(server.active_pid(), Some(a.pid));
    let up = server.input(key_event(30, false), at(5));
    assert_eq!(
        inputs(&up).iter().map(|&(to, _)| to).collect::<Vec<_>>(),
        [b.id]
    );
    assert_eq!(server.active_pid(), Some(a.pid));
    let next = server.input(key_event(30, true), at(6));
    assert_eq!(
        inputs(&next).iter().map(|&(to, _)| to).collect::<Vec<_>>(),
        [a.id]
    );
}

#[test]
fn moves_of_a_tracking_app_are_for_its_open_menu_wherever_the_pointer_is() {
    let mut server = server();
    let (finder, _) = connect(&mut server, 10);
    let (other, _) = connect(&mut server, 20);
    let browser = add_window(
        &mut server,
        finder,
        "Browser",
        WindowLevel::Normal,
        rect(300, 200, 400, 300),
    );
    let image = add_window(
        &mut server,
        finder,
        "Bar image",
        WindowLevel::MainMenu,
        rect(0, 0, 1280, 24),
    );
    let _ = send(&mut server, finder, menu_bars(image, None));
    let menu = add_window(
        &mut server,
        finder,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(600, 30, 100, 100),
    );
    let _other_window = add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(900, 400, 200, 200),
    );
    let _ = move_pointer(&mut server, 1200, 700, at(1));
    let _ = set_background_mask(&mut server, finder, TRACKING_MASK);
    let for_finder = |fx: &Effects| events_to(fx, finder.id);

    // Over its own browser window and over its menu bar: once each, for the menu window.
    for (time, (x, y)) in [(at(2), (350, 250)), (at(3), (200, 12))] {
        let moved = move_pointer(&mut server, x, y, time);
        let [event] = for_finder(&moved)[..] else {
            panic!("one move at {x},{y}");
        };
        assert_eq!((event.wid, event.owner), (menu.1, finder.id), "at {x},{y}");
        assert_eq!(event.window_position, WindowPoint::new(x - 600, y - 30));
    }
    // Over the menu itself nothing changes.
    let moved = move_pointer(&mut server, 650, 60, at(4));
    let [event] = for_finder(&moved)[..] else {
        panic!("one move over the menu");
    };
    assert_eq!(event.wid, menu.1);
    // A move over another app's window is still the background move, for the menu.
    let moved = move_pointer(&mut server, 950, 450, at(5));
    assert_eq!(
        for_finder(&moved)
            .iter()
            .map(|event| event.wid)
            .collect::<Vec<_>>(),
        [menu.1]
    );
    // The other app is not affected: its own moves are for its own window.
    assert_eq!(
        events_to(&moved, other.id)
            .iter()
            .map(|event| event.wid)
            .collect::<Vec<_>>()
            .len(),
        1
    );

    // A drag stays with the window that got the press.
    let _ = move_pointer(&mut server, 350, 250, at(6));
    let _ = server.input(left(true), at(7));
    let dragged = move_pointer(&mut server, 400, 300, at(8));
    assert_eq!(
        for_finder(&dragged)
            .iter()
            .map(|event| event.wid)
            .collect::<Vec<_>>(),
        [browser.1]
    );
    let _ = server.input(left(false), at(9));

    // With the menu ordered out, or the mask cleared, moves go to the window under the pointer.
    let _ = run(&mut server, order(finder, menu, OrderPlace::Out));
    let moved = move_pointer(&mut server, 350, 260, at(10));
    assert_eq!(
        for_finder(&moved)
            .iter()
            .map(|event| event.wid)
            .collect::<Vec<_>>(),
        [browser.1]
    );
    let _ = run(&mut server, order(finder, menu, OrderPlace::Above));
    let _ = set_background_mask(&mut server, finder, EventMask::empty());
    let moved = move_pointer(&mut server, 350, 270, at(11));
    assert_eq!(
        for_finder(&moved)
            .iter()
            .map(|event| event.wid)
            .collect::<Vec<_>>(),
        [browser.1]
    );
}

/// The `InputState` messages in `fx`, with their recipients.
fn input_states(fx: &Effects) -> Vec<(ConnectionId, MouseButtons, Modifiers)> {
    fx.deliveries
        .iter()
        .filter_map(|delivery| match delivery.message {
            ServerMessage::InputState { buttons, modifiers } => {
                Some((delivery.to, buttons, modifiers))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn every_client_is_told_when_the_buttons_or_modifiers_change_before_the_event() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    add_window(
        &mut server,
        a,
        "A",
        WindowLevel::Normal,
        rect(0, 0, 100, 100),
    );
    let _ = move_pointer(&mut server, 10, 10, at(1));
    let left_mask = MouseButton::Left.mask();

    // A press: both clients hear first, and a's own press event follows its state.
    let press = server.input(left(true), at(2));
    assert_eq!(
        input_states(&press),
        [
            (a.id, left_mask, Modifiers::empty()),
            (b.id, left_mask, Modifiers::empty())
        ]
    );
    let first_event = press
        .deliveries
        .iter()
        .position(|delivery| matches!(delivery.message, ServerMessage::Input(_)))
        .expect("the press event");
    assert!(
        press.deliveries[..first_event]
            .iter()
            .all(|delivery| matches!(delivery.message, ServerMessage::InputState { .. })),
        "the state comes ahead of every event"
    );
    assert_eq!(first_event, 2);

    // Motion changes nothing, and a release clears the button.
    assert!(input_states(&move_pointer(&mut server, 20, 20, at(3))).is_empty());
    let release = server.input(left(false), at(4));
    assert_eq!(input_states(&release)[0].1, MouseButtons::empty());
    assert_eq!(input_states(&release).len(), 2);

    // Shift down and up, and Caps Lock on and off (which keeps its state after the key goes up).
    let shift = server.input(key_event(42, true), at(5));
    assert_eq!(input_states(&shift)[0].2, Modifiers::LEFT_SHIFT);
    let shift_up = server.input(key_event(42, false), at(6));
    assert_eq!(input_states(&shift_up)[0].2, Modifiers::empty());
    let caps = server.input(key_event(58, true), at(7));
    assert_eq!(input_states(&caps)[0].2, Modifiers::CAPS_LOCK);
    assert!(input_states(&server.input(key_event(58, false), at(8))).is_empty());
    let caps_off = server.input(key_event(58, true), at(9));
    assert_eq!(input_states(&caps_off)[0].2, Modifiers::empty());
    let _ = server.input(key_event(58, false), at(10));
}

#[test]
fn a_client_that_connects_gets_the_current_state_and_release_all_clears_it_for_everyone() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let _ = server.input(key_event(42, true), at(1));
    let _ = server.input(left(true), at(2));

    let late = open(&mut server, 20);
    let header = Header {
        pid: late.pid,
        seq: Seq(42),
    };
    let fx = server.handle(late.id, header, ClientMessage::Connect, &[]);
    let messages: Vec<_> = fx
        .deliveries
        .iter()
        .map(|delivery| &delivery.message)
        .collect();
    assert!(matches!(messages[0], ServerMessage::Reply(_)));
    assert!(matches!(
        messages[1],
        ServerMessage::InputState { buttons, modifiers }
            if *buttons == MouseButton::Left.mask() && *modifiers == Modifiers::LEFT_SHIFT
    ));

    let cleared = server.input(Input::ReleaseAll, at(3));
    let states = input_states(&cleared);
    assert_eq!(
        states.iter().map(|&(to, ..)| to).collect::<Vec<_>>(),
        [a.id, late.id]
    );
    assert!(
        states
            .iter()
            .all(|&(_, buttons, modifiers)| buttons.is_empty() && modifiers.is_empty())
    );
}

#[test]
fn only_the_front_app_hides_the_cursor_and_only_until_the_pointer_moves() {
    let mut server = server();
    let (front, _) = connect(&mut server, 10);
    let (behind, _) = connect(&mut server, 20);
    let bounds = rect(0, 0, 400, 400);
    add_window(&mut server, behind, "Behind", WindowLevel::Normal, bounds);
    add_window(&mut server, front, "Front", WindowLevel::Normal, bounds);
    let _ = move_pointer(&mut server, 50, 60, at(1));
    let here = Some(DesktopPoint::new(50, 60));
    assert!(!server.obscure_cursor(behind.pid));
    assert_eq!(server.cursor_position(), here);
    assert!(server.obscure_cursor(front.pid));
    assert!(!server.obscure_cursor(front.pid), "hidden already");
    assert_eq!(server.cursor_position(), None);
    assert_eq!(server.pointer_position(), DesktopPoint::new(50, 60));
    // Typing goes on without it, and so does a move that goes nowhere.
    let _ = server.input(key_event(30, true), at(2));
    let _ = move_pointer(&mut server, 50, 60, at(3));
    assert_eq!(server.cursor_position(), None);
    let _ = move_pointer(&mut server, 51, 60, at(4));
    assert_eq!(server.cursor_position(), Some(DesktopPoint::new(51, 60)));
}

#[test]
fn key_events_carry_the_receiving_connection_as_owner_and_pointer_events_the_windows() {
    let (mut server, a, b, _, _) = two_apps();
    // B is active: its presses and releases name B's connection, never the default.
    let down = server.input(key_event(30, true), at(1));
    let [(to, event)] = inputs(&down)[..] else {
        panic!("one key event");
    };
    assert_eq!((to, event.owner), (b.id, b.id));
    let up = server.input(key_event(30, false), at(2));
    assert_eq!(inputs(&up)[0].1.owner, b.id);
    // Modifier keys are key events too.
    let shift = server.input(key_event(42, true), at(3));
    assert_eq!(inputs(&shift)[0].1.owner, b.id);

    // A release synthesized by ReleaseAll goes to the app that got the press, with its connection.
    let released = server.input(Input::ReleaseAll, at(4));
    let keys: Vec<_> = inputs(&released)
        .into_iter()
        .filter(|(_, event)| matches!(event.action, InputAction::Key { .. }))
        .collect();
    assert_eq!(keys.len(), 1);
    assert_eq!((keys[0].0, keys[0].1.owner), (b.id, b.id));

    // A pointer event keeps the connection of the window's owner, not the receiver's.
    let _ = move_pointer(&mut server, 10, 110, at(5));
    let press = server.input(left(true), at(6));
    let [(to, event)] = inputs(&press)[..] else {
        panic!("one press");
    };
    assert_eq!((to, event.owner), (a.id, a.id));
}
