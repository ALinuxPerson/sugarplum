//! Which app is in front, and which window has the keyboard.

use sugarplum_models::{
    ConnectionId, FrontOptions, HostTime, MouseButton, OrderPlace, Pid, WindowId, WindowLevel,
    WindowTags, activation_tag,
};
use sugarplum_protocol::{AppPolicy, ClientMessage, Metadata, ServerMessage};
use sugarplum_windowserver_base::{Effects, Input, Window, WindowKey};

use crate::support::{
    Client, Server, activations, add_window, add_window_quietly, at, connect, events_to, exchange,
    highlight_x, inputs, key_event, left, menu_bars, move_pointer, order, rect, request_front, run,
    send, server, two_apps,
};

#[test]
fn activate_pid_raises_target_windows_and_updates_active_pid() {
    let mut server = server();
    let (calculator, _) = connect(&mut server, 10);
    let (finder, _) = connect(&mut server, 20);
    let (dock, _) = connect(&mut server, 30);
    let normal = WindowLevel::Normal;
    let small = rect(100, 100, 200, 200);
    let calculator_window = add_window(&mut server, calculator, "Calculator", normal, small);
    let large = rect(100, 100, 400, 400);
    let finder_window = add_window(&mut server, finder, "Finder", normal, large);
    let screen = rect(0, 0, 1280, 800);
    add_window(&mut server, dock, "Dock", WindowLevel::Dock, screen);
    assert_eq!(server.active_pid(), Some(finder.pid));

    let activate = request_front(Pid(10), FrontOptions::ALL_WINDOWS);
    assert!(send(&mut server, dock, activate).redraw);
    assert_eq!(server.active_pid(), Some(Pid(10)));
    assert_eq!(server.front_window(), Some(calculator_window));
    assert_eq!(server.front_window_for(Pid(20)), Some(finder_window));
}

const fn release(client: Client, window: WindowKey) -> (Client, ClientMessage) {
    (client, ClientMessage::Release { wid: window.1 })
}

#[test]
fn closing_the_front_window_activates_the_next_app_once_whether_ordered_out_or_released() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    add_window(&mut server, a, "A", normal, rect(0, 0, 300, 300));
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 300, 300));
    assert_eq!(server.active_pid(), Some(b.pid));

    // AppKit orders the window out and then releases it.
    let out = run(&mut server, order(b, b_window, OrderPlace::Out));
    assert_eq!(server.active_pid(), Some(a.pid));
    assert_eq!(activations(&out), [(b.id, false), (a.id, true)]);
    let released = run(&mut server, release(b, b_window));
    assert!(activations(&released).is_empty());
    assert_eq!(server.active_pid(), Some(a.pid));
}

#[test]
fn releasing_the_front_window_without_ordering_it_out_still_activates_the_next_app() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    add_window(&mut server, a, "A", normal, rect(0, 0, 300, 300));
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 300, 300));
    let released = run(&mut server, release(b, b_window));
    assert_eq!(activations(&released), [(b.id, false), (a.id, true)]);
}

#[test]
fn a_menu_ordered_out_never_moves_activation_or_the_key_window() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    add_window(&mut server, a, "A", normal, rect(0, 0, 300, 300));
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 300, 300));
    let menu = add_window(
        &mut server,
        b,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(120, 120, 80, 80),
    );
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(b_window));
    let out = run(&mut server, order(b, menu, OrderPlace::Out));
    assert!(activations(&out).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(b_window));
    assert!(activations(&run(&mut server, release(b, menu))).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
}

#[test]
fn a_menu_of_an_app_with_only_a_desktop_window_does_not_activate_another_app() {
    let mut server = server();
    let (finder, _) = connect(&mut server, 10);
    let (calculator, _) = connect(&mut server, 20);
    // The desktop window is the lowest, so a click on it activates Finder with Calculator's window above.
    let desktop = rect(0, 0, 1280, 800);
    add_window(
        &mut server,
        finder,
        "Desktop",
        WindowLevel::DesktopIcon,
        desktop,
    );
    let calculator_rect = rect(0, 0, 300, 300);
    add_window(
        &mut server,
        calculator,
        "Calculator",
        WindowLevel::Normal,
        calculator_rect,
    );
    let popup = WindowLevel::PopUpMenu;
    let menu = add_window(&mut server, finder, "Menu", popup, rect(500, 400, 80, 80));
    let _ = move_pointer(&mut server, 900, 700, at(1));
    let _ = server.input(left(true), at(2));
    let _ = server.input(left(false), at(3));
    assert_eq!(server.active_pid(), Some(finder.pid));
    let out = run(&mut server, order(finder, menu, OrderPlace::Out));
    assert!(activations(&out).is_empty());
    assert_eq!(server.active_pid(), Some(finder.pid));
}

#[test]
fn ordering_a_window_out_and_in_again_keeps_the_app_active_when_it_has_another() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    add_window(&mut server, a, "A", normal, rect(0, 0, 300, 300));
    add_window(&mut server, b, "B1", normal, rect(100, 100, 300, 300));
    let second = add_window(&mut server, b, "B2", normal, rect(150, 150, 300, 300));
    assert_eq!(server.active_pid(), Some(b.pid));
    let out = run(&mut server, order(b, second, OrderPlace::Out));
    assert!(activations(&out).is_empty());
    let back = run(&mut server, order(b, second, OrderPlace::Above));
    assert!(activations(&back).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(second));
}

const KEY_LEFTMETA: u32 = 125;

/// The index of the first delivery in `fx` that `matches`.
fn position(fx: &Effects, matches: impl Fn(&ServerMessage) -> bool) -> Option<usize> {
    fx.deliveries
        .iter()
        .position(|delivery| matches(&delivery.message))
}

const fn button_input(button: MouseButton, down: bool) -> Input {
    Input::Button {
        code: button.evdev(),
        down,
    }
}

const fn deferred_ordering(window: WindowKey) -> ClientMessage {
    ClientMessage::DeferredOrdering { wid: window.1 }
}

fn tags(window: WindowKey, bit: u8, clear: bool) -> ClientMessage {
    ClientMessage::WindowTags {
        wid: window.1,
        mask: WindowTags::bit(bit),
        clear,
    }
}

/// The pointer over A's visible part, away from B.
fn point_at_a(server: &mut Server) {
    let _ = move_pointer(server, 10, 110, at(1));
}

#[test]
fn a_front_request_before_the_first_window_activates_the_target_and_raises_nothing() {
    let (mut server, a, b, a_window, b_window) = two_apps();
    let (agent, _) = connect(&mut server, 30);
    // The agent has no window, but a record naming a highlight, which shows once it owns the bar.
    let record = menu_bars((agent.pid, WindowId::NONE), Some(130.0));
    let _ = send(&mut server, agent, record);
    assert_eq!(highlight_x(&server), None);

    let fx = send(
        &mut server,
        agent,
        request_front(agent.pid, FrontOptions::empty()),
    );
    assert_eq!(server.active_pid(), Some(agent.pid));
    assert_eq!(activations(&fx), [(b.id, false), (agent.id, true)]);
    assert!(fx.redraw);
    assert_eq!(highlight_x(&server), Some(130.0));
    // Nothing was raised.
    assert_eq!(server.front_window(), Some(b_window));
    assert_eq!(server.front_window_for(a.pid), Some(a_window));

    // The same request again changes nothing.
    let again = send(
        &mut server,
        agent,
        request_front(agent.pid, FrontOptions::empty()),
    );
    assert!(activations(&again).is_empty());
    assert!(!again.redraw);
}

#[test]
fn a_ui_element_asked_to_be_front_does_not_take_the_bar() {
    let (mut server, _, b, _, _) = two_apps();
    let (agent, _) = connect(&mut server, 30);
    let policy = ClientMessage::AppPolicy(AppPolicy::UiElement);
    let _ = send(&mut server, agent, policy);
    let _ = send(
        &mut server,
        b,
        menu_bars((b.pid, WindowId::NONE), Some(216.0)),
    );
    let _ = send(
        &mut server,
        agent,
        menu_bars((agent.pid, WindowId::NONE), Some(5.0)),
    );
    assert_eq!(highlight_x(&server), Some(216.0));
    let fx = send(
        &mut server,
        agent,
        request_front(agent.pid, FrontOptions::empty()),
    );
    assert_eq!(activations(&fx), [(b.id, false), (agent.id, true)]);
    assert_eq!(highlight_x(&server), Some(216.0));
}

#[test]
fn only_the_all_windows_option_raises_the_targets_windows() {
    let (mut server, a, b, a_window, b_window) = two_apps();
    let a_second = add_window(
        &mut server,
        a,
        "A2",
        WindowLevel::Normal,
        rect(0, 400, 100, 100),
    );
    // A's own order-in put A2 on top; put B back on top.
    let _ = run(&mut server, order(b, b_window, OrderPlace::Front));
    assert_eq!(server.front_window(), Some(b_window));

    let fx = send(&mut server, b, request_front(a.pid, FrontOptions::empty()));
    assert_eq!(server.active_pid(), Some(a.pid));
    assert!(fx.redraw);
    assert_eq!(server.front_window(), Some(b_window));

    let _ = send(&mut server, a, request_front(b.pid, FrontOptions::empty()));
    let all = send(
        &mut server,
        b,
        request_front(a.pid, FrontOptions::ALL_WINDOWS),
    );
    assert!(all.redraw);
    assert_eq!(server.front_window(), Some(a_second));
    assert_eq!(server.front_window_for(a.pid), Some(a_second));
    // Both of A's windows are above B's, in their old order.
    let order: Vec<_> = server.visible_windows().map(Window::key).collect();
    assert_eq!(order, [b_window, a_window, a_second]);
    // Already active: raising alone still counts as a change on screen.
    let _ = run(&mut server, order_front(b, b_window));
    assert!(
        send(
            &mut server,
            b,
            request_front(a.pid, FrontOptions::ALL_WINDOWS)
        )
        .redraw
    );
}

const fn order_front(client: Client, window: WindowKey) -> (Client, ClientMessage) {
    order(client, window, OrderPlace::Front)
}

#[test]
fn a_front_request_for_a_process_with_no_connection_is_dropped() {
    let (mut server, _, b, _, _) = two_apps();
    let fx = send(
        &mut server,
        b,
        request_front(Pid(99), FrontOptions::ALL_WINDOWS),
    );
    assert!(fx.deliveries.is_empty());
    assert!(!fx.redraw);
    assert_eq!(server.active_pid(), Some(b.pid));
    let none = send(
        &mut server,
        b,
        request_front(Pid::default(), FrontOptions::empty()),
    );
    assert!(none.deliveries.is_empty());
}

#[test]
fn a_windows_first_flush_or_order_in_does_not_activate_its_app() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let first = add_window_quietly(
        &mut server,
        a,
        "A",
        WindowLevel::Normal,
        rect(0, 0, 100, 100),
    );
    assert_eq!(server.active_pid(), None);
    let fx = run(&mut server, order(a, first, OrderPlace::Above));
    assert!(activations(&fx).is_empty());
    assert_eq!(server.active_pid(), None);
    // Without an active app, the owner of the front window still gets keys, and a press activates it.
    let _ = server.input(key_event(30, true), at(1));
    assert_eq!(server.active_pid(), Some(a.pid));
}

#[test]
fn a_left_press_activates_at_the_release_and_raises_the_window_then() {
    let (mut server, a, b, a_window, b_window) = two_apps();
    point_at_a(&mut server);
    let press = server.input(left(true), at(2));
    assert!(activations(&press).is_empty());
    assert!(!press.redraw);
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(b_window));
    assert_eq!(events_to(&press, a.id).len(), 1);

    let release = server.input(left(false), at(3));
    assert_eq!(activations(&release), [(b.id, false), (a.id, true)]);
    assert!(release.redraw);
    assert_eq!(server.active_pid(), Some(a.pid));
    assert_eq!(server.front_window(), Some(a_window));
    // The activation comes ahead of the release the app receives.
    let activated = position(&release, |m| matches!(m, ServerMessage::AppActivate { .. }));
    let delivered = position(&release, |m| matches!(m, ServerMessage::Input(_)));
    assert!(activated < delivered);
}

#[test]
fn deferred_ordering_during_the_press_activates_at_once_and_the_release_does_nothing_more() {
    let (mut server, a, b, a_window, _) = two_apps();
    point_at_a(&mut server);
    let _ = server.input(left(true), at(2));
    // Not the owner of the pending click: nothing happens.
    let stray = send(&mut server, b, deferred_ordering(a_window));
    assert!(activations(&stray).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));

    let fx = send(&mut server, a, deferred_ordering(a_window));
    assert_eq!(activations(&fx), [(b.id, false), (a.id, true)]);
    assert!(fx.redraw);
    assert_eq!(server.active_pid(), Some(a.pid));
    assert_eq!(server.front_window(), Some(a_window));

    // Asking twice, or for a window without a pending click, does nothing.
    assert!(activations(&send(&mut server, a, deferred_ordering(a_window))).is_empty());
    let release = server.input(left(false), at(3));
    assert!(activations(&release).is_empty());
    assert!(!release.redraw);
    assert_eq!(events_to(&release, a.id).len(), 1);
}

#[test]
fn a_new_press_replaces_the_pending_click_and_a_gone_window_cancels_it() {
    let (mut server, a, b, a_window, b_window) = two_apps();
    point_at_a(&mut server);
    let _ = server.input(left(true), at(2));
    // A second press on B's window (the first release was lost) replaces the pending click on A.
    let _ = move_pointer(&mut server, 250, 150, at(3));
    let _ = server.input(left(true), at(4));
    let stale = send(&mut server, a, deferred_ordering(a_window));
    assert!(activations(&stale).is_empty());
    let _ = server.input(left(false), at(5));
    assert_eq!(server.active_pid(), Some(b.pid));

    // The window goes away before the release.
    point_at_a(&mut server);
    let _ = server.input(left(true), at(6));
    let _ = run(&mut server, release(a, a_window));
    let fx = server.input(left(false), at(7));
    assert!(activations(&fx).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(b_window));
}

#[test]
fn right_middle_and_command_left_presses_are_delivered_but_never_activate() {
    let (mut server, a, b, a_window, _) = two_apps();
    for button in [MouseButton::Right, MouseButton::Center] {
        point_at_a(&mut server);
        let press = server.input(button_input(button, true), at(2));
        assert_eq!(events_to(&press, a.id).len(), 1);
        let release = server.input(button_input(button, false), at(3));
        assert_eq!(events_to(&release, a.id).len(), 1);
        assert!(activations(&release).is_empty());
        assert_eq!(server.active_pid(), Some(b.pid));
        // Not even when the app asks.
        assert!(activations(&send(&mut server, a, deferred_ordering(a_window))).is_empty());
    }

    let _ = server.input(key_event(KEY_LEFTMETA, true), at(4));
    let press = server.input(left(true), at(5));
    assert_eq!(events_to(&press, a.id).len(), 1);
    assert!(activations(&send(&mut server, a, deferred_ordering(a_window))).is_empty());
    let release = server.input(left(false), at(6));
    assert_eq!(events_to(&release, a.id).len(), 1);
    assert!(activations(&release).is_empty());
    let _ = server.input(key_event(KEY_LEFTMETA, false), at(7));
    assert_eq!(server.active_pid(), Some(b.pid));
    // A plain click then does.
    let _ = server.input(left(true), at(8));
    let _ = server.input(left(false), at(9));
    assert_eq!(server.active_pid(), Some(a.pid));
}

/// A is an app with a window and a nonactivating panel (tag bit 16); B, with the window on top, is
/// the front app and has the bar.
fn panel_setup() -> (Server, Client, Client, WindowKey, WindowKey) {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    let panel = add_window(&mut server, a, "Panel", normal, rect(500, 100, 100, 100));
    let _ = send(
        &mut server,
        a,
        tags(panel, activation_tag::PREVENTS_ACTIVATION, false),
    );
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 200, 200));
    let _ = send(
        &mut server,
        a,
        menu_bars((a.pid, WindowId::NONE), Some(5.0)),
    );
    let _ = send(
        &mut server,
        b,
        menu_bars((b.pid, WindowId::NONE), Some(216.0)),
    );
    assert_eq!(server.active_pid(), Some(b.pid));
    (server, a, b, panel, b_window)
}

fn click(server: &mut Server, x: i32, y: i32, time: HostTime) -> (Effects, Effects) {
    let later = |nanos| at(time.as_nanos() + nanos);
    let _ = move_pointer(server, x, y, time);
    (
        server.input(left(true), later(1)),
        server.input(left(false), later(2)),
    )
}

fn key_targets(fx: &Effects) -> Vec<ConnectionId> {
    inputs(fx).iter().map(|&(to, _)| to).collect()
}

#[test]
fn a_click_in_a_nonactivating_panel_gives_it_the_keys_while_the_front_app_keeps_the_front() {
    let (mut server, a, b, panel, b_window) = panel_setup();
    let (press, release) = click(&mut server, 510, 110, at(1));
    assert!(activations(&press).is_empty() && activations(&release).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(highlight_x(&server), Some(216.0));
    // The panel was raised, and B's window is still where it was below it.
    assert_eq!(server.front_window(), Some(panel));
    assert!(server.window(b_window).is_some());

    // Keys go to the panel's app, and never activate it.
    let down = server.input(key_event(30, true), at(5));
    assert_eq!(key_targets(&down), [a.id]);
    assert!(activations(&down).is_empty());
    let up = server.input(key_event(30, false), at(6));
    assert_eq!(key_targets(&up), [a.id]);
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(highlight_x(&server), Some(216.0));

    // A click on the front app's own window returns the keys to it.
    let (_, release) = click(&mut server, 150, 150, at(10));
    assert!(activations(&release).is_empty());
    assert_eq!(
        key_targets(&server.input(key_event(30, true), at(20))),
        [b.id]
    );
}

#[test]
fn a_release_follows_the_press_when_the_keys_move_in_between() {
    let (mut server, a, b, _, _) = panel_setup();
    let _ = click(&mut server, 510, 110, at(1));
    let down = server.input(key_event(30, true), at(5));
    assert_eq!(key_targets(&down), [a.id]);
    let _ = click(&mut server, 150, 150, at(10));
    let up = server.input(key_event(30, false), at(20));
    assert_eq!(key_targets(&up), [a.id]);
    assert_eq!(
        key_targets(&server.input(key_event(30, true), at(21))),
        [b.id]
    );
}

#[test]
fn the_panels_release_or_order_out_returns_the_keys_to_the_front_app() {
    for released in [false, true] {
        let (mut server, a, b, panel, _) = panel_setup();
        let _ = click(&mut server, 510, 110, at(1));
        assert_eq!(
            key_targets(&server.input(key_event(30, true), at(5))),
            [a.id]
        );
        let _ = server.input(key_event(30, false), at(6));
        let message = if released {
            release(a, panel)
        } else {
            order(a, panel, OrderPlace::Out)
        };
        let _ = run(&mut server, message);
        assert_eq!(server.active_pid(), Some(b.pid));
        assert_eq!(
            key_targets(&server.input(key_event(30, true), at(7))),
            [b.id]
        );
        let _ = server.input(key_event(30, false), at(8));
        // Ordering the panel in again does not bring the override back.
        if !released {
            let _ = run(&mut server, order(a, panel, OrderPlace::Above));
            assert_eq!(
                key_targets(&server.input(key_event(30, true), at(9))),
                [b.id]
            );
        }
    }
}

#[test]
fn a_front_request_ends_the_key_focus() {
    let (mut server, a, b, _, _) = panel_setup();
    let _ = click(&mut server, 510, 110, at(1));
    assert_eq!(
        key_targets(&server.input(key_event(30, true), at(5))),
        [a.id]
    );
    let _ = server.input(key_event(30, false), at(6));
    let _ = send(&mut server, a, request_front(a.pid, FrontOptions::empty()));
    assert_eq!(server.active_pid(), Some(a.pid));
    let _ = send(&mut server, a, request_front(b.pid, FrontOptions::empty()));
    assert_eq!(
        key_targets(&server.input(key_event(30, true), at(7))),
        [b.id]
    );
}

#[test]
fn tag_bits_other_than_16_are_stored_but_change_nothing_about_a_click() {
    let (mut server, a, _, a_window, _) = two_apps();
    for bit in [
        activation_tag::AVOIDS_ACTIVATION,
        activation_tag::DEFER_ORDERING,
        activation_tag::DEFER_ACTIVATION,
        activation_tag::IGNORE_AS_FRONT_WINDOW,
    ] {
        let _ = send(&mut server, a, tags(a_window, bit, false));
    }
    let metadata: Metadata = exchange(
        &mut server,
        a,
        ClientMessage::WindowMetadata { wid: a_window.1 },
    )
    .body()
    .expect("metadata");
    assert_eq!(
        metadata.tags.as_u128(),
        (1 << 15) | (1 << 19) | (1 << 20) | (1 << 21)
    );
    let _ = click(&mut server, 10, 110, at(30));
    assert_eq!(server.active_pid(), Some(a.pid));
}

#[test]
fn a_click_on_a_desktop_window_activates_its_app_but_stays_below_app_windows() {
    let mut server = server();
    let (finder, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let desktop = add_window(
        &mut server,
        finder,
        "Desktop",
        WindowLevel::DesktopIcon,
        rect(0, 0, 1280, 800),
    );
    let window = add_window(
        &mut server,
        b,
        "B",
        WindowLevel::Normal,
        rect(100, 100, 200, 200),
    );
    assert_eq!(server.active_pid(), Some(b.pid));
    let _ = click(&mut server, 800, 500, at(1));
    assert_eq!(server.active_pid(), Some(finder.pid));
    let order: Vec<_> = server.visible_windows().map(Window::key).collect();
    assert_eq!(order, [desktop, window]);
}

#[test]
fn an_all_windows_request_raises_each_window_within_its_level() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let desktop = add_window(
        &mut server,
        a,
        "Desktop",
        WindowLevel::DesktopIcon,
        rect(0, 0, 1280, 800),
    );
    let a_window = add_window(
        &mut server,
        a,
        "A",
        WindowLevel::Normal,
        rect(0, 300, 100, 100),
    );
    let b_window = add_window(
        &mut server,
        b,
        "B",
        WindowLevel::Normal,
        rect(100, 100, 200, 200),
    );
    let _ = send(
        &mut server,
        b,
        request_front(a.pid, FrontOptions::ALL_WINDOWS),
    );
    let order: Vec<_> = server.visible_windows().map(Window::key).collect();
    assert_eq!(order, [desktop, b_window, a_window]);
}
