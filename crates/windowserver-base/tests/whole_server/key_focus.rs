//! Taking the keys from the front app, who gets them back, and what each one concerned is to be told.

use sugarplum_models::{
    ConnectionId, FrontOptions, KeyFocusId, KeyFocusOptions, MouseButton, Pid, WindowLevel,
    WindowTags,
};
use sugarplum_skylight_protocol::connection::event_stream::ProcessNotification;
use sugarplum_skylight_protocol::connection::{ReleaseKeyFocusWithID, StealKeyFocusReturningID};
use sugarplum_windowserver_base::Input;

use crate::client::word;
use crate::support::{
    Client, Event, Outcome, Server, add_window_quietly, at, connect, events_to, inputs, key_event,
    left, move_pointer, rect, request_front, send, set_tags, succeeded, two_apps,
};
use Notice::{Displaced, Returned, Taken, TypingGained, TypingLost};

/// What Control Center sends for a click on one of its items.
const RESUMES: KeyFocusOptions = KeyFocusOptions::RESUMES;
const PERSISTS: KeyFocusOptions = KeyFocusOptions::PERSISTS;
/// Nothing asked for: the keys and the typing focus, until another takes them.
const PLAIN: KeyFocusOptions = KeyFocusOptions::empty();
const NOT_TYPING: KeyFocusOptions = KeyFocusOptions::NOT_TYPING;

const KEY_A: u32 = 30;

/// The front app is told, or has something.
const fn front(client: Client) -> Pid {
    client.pid
}

/// An app that took the keys is told, or has something.
const fn taker(client: Client) -> Pid {
    client.pid
}

/// What an app is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Notice {
    Taken,
    Displaced,
    Returned,
    TypingGained,
    TypingLost,
}

/// The notices in `fx`: whom to tell, what, who has it now and whether the typing focus goes with it.
fn notices(server: &Server, fx: &Outcome) -> Vec<(Pid, Notice, Pid, bool)> {
    fx.events
        .iter()
        .filter_map(|&(to, event)| {
            let Event::KeyFocus {
                kind,
                holder,
                typing,
            } = event
            else {
                return None;
            };
            let notice = match kind {
                ProcessNotification::KEY_FOCUS_TAKEN => Taken,
                ProcessNotification::KEY_FOCUS_DISPLACED => Displaced,
                ProcessNotification::KEY_FOCUS_RETURNED => Returned,
                ProcessNotification::TYPING_FOCUS_CHANGED if typing => TypingGained,
                ProcessNotification::TYPING_FOCUS_CHANGED => TypingLost,
                other => panic!("{other:?}"),
            };
            Some((server.pid_of(to).unwrap(), notice, holder, typing))
        })
        .collect()
}

/// Take the keys. `None` if they are refused.
fn try_take(
    server: &mut Server,
    client: Client,
    options: KeyFocusOptions,
) -> (Option<KeyFocusId>, Outcome) {
    let fx = send(server, client, &StealKeyFocusReturningID { options });
    let answer = fx.reply.as_ref().expect("an answer");
    let id = succeeded(&fx).then(|| KeyFocusId(word(answer, 12)));
    (id, fx)
}

fn take(server: &mut Server, client: Client, options: KeyFocusOptions) -> (KeyFocusId, Outcome) {
    let (id, fx) = try_take(server, client, options);
    (id.expect("the keys"), fx)
}

fn release(server: &mut Server, client: Client, id: KeyFocusId) -> Option<Outcome> {
    let fx = send(server, client, &ReleaseKeyFocusWithID { id });
    succeeded(&fx).then_some(fx)
}

/// Who gets a key that is pressed and released.
fn typed(server: &mut Server) -> Vec<ConnectionId> {
    let mut to = Vec::new();
    for down in [true, false] {
        let fx = server.input(key_event(KEY_A, down), at(1));
        to.extend(inputs(&fx).iter().map(|&(to, event)| {
            // Keys name their receiver as owner.
            assert_eq!(event.owner, to);
            to
        }));
    }
    to
}

/// The front app, and two others that take keys.
fn three_apps() -> (Server, Client, Client, Client) {
    let (mut server, _, app, _, _) = two_apps();
    let first = connect(&mut server, 30);
    let second = connect(&mut server, 40);
    (server, app, first, second)
}

#[test]
fn a_taker_gets_the_keys_until_it_releases_them() {
    let (mut server, app, extra, _) = three_apps();
    assert_eq!(typed(&mut server), [app.id; 2]);
    let (id, fx) = take(&mut server, extra, RESUMES);
    assert_eq!(id, KeyFocusId(101));
    assert_eq!(
        notices(&server, &fx),
        [
            (front(app), Taken, taker(extra), true),
            (taker(extra), TypingGained, taker(extra), true)
        ]
    );
    assert_eq!(server.key_focus_taker(), Some(extra.id));
    assert_eq!(typed(&mut server), [extra.id; 2]);
    // The front app stays the front one.
    assert_eq!(server.active_pid(), Some(app.pid));
    let fx = release(&mut server, extra, id).expect("released");
    assert_eq!(
        notices(&server, &fx),
        [
            (taker(extra), TypingLost, front(app), false),
            (front(app), Returned, front(app), true)
        ]
    );
    assert_eq!(typed(&mut server), [app.id; 2]);
}

#[test]
fn a_taker_can_leave_the_typing_focus_where_it_is() {
    let (mut server, app, extra, _) = three_apps();
    let (id, fx) = take(&mut server, extra, PERSISTS | RESUMES | NOT_TYPING);
    assert_eq!(
        notices(&server, &fx),
        [(front(app), Taken, taker(extra), false)]
    );
    assert_eq!(typed(&mut server), [extra.id; 2]);
    let fx = release(&mut server, extra, id).expect("released");
    // The front app has both again, though it never lost the typing focus.
    assert_eq!(
        notices(&server, &fx),
        [(front(app), Returned, front(app), true)]
    );
}

#[test]
fn only_an_app_behind_the_front_one_takes_the_keys() {
    let (mut server, app, extra, _) = three_apps();
    let (id, fx) = try_take(&mut server, app, RESUMES);
    assert_eq!(id, None);
    assert_eq!(
        (notices(&server, &fx), server.key_focus_taker()),
        (vec![], None)
    );
    // From one that took them the front app can.
    let _ = take(&mut server, extra, RESUMES);
    let (_, fx) = take(&mut server, app, RESUMES);
    assert_eq!(
        notices(&server, &fx)[0],
        (taker(extra), Taken, taker(app), true)
    );
}

#[test]
fn a_head_that_resumes_gets_the_keys_back_and_another_is_dropped() {
    let (mut server, app, first, second) = three_apps();
    let (below, _) = take(&mut server, first, RESUMES);
    let (above, fx) = take(&mut server, second, PLAIN);
    assert_eq!(
        notices(&server, &fx),
        [
            (taker(first), Taken, taker(second), true),
            (taker(second), TypingGained, taker(second), true)
        ]
    );
    let fx = release(&mut server, second, above).expect("released");
    assert_eq!(
        notices(&server, &fx),
        [
            (taker(second), TypingLost, taker(first), false),
            (taker(first), Returned, taker(first), true)
        ]
    );
    assert_eq!(typed(&mut server), [first.id; 2]);
    assert!(release(&mut server, first, below).is_some());

    // Without the option it is told that it is out, and its id is no longer one. The front app hears nothing.
    let (dropped, _) = take(&mut server, first, PLAIN);
    let (id, fx) = take(&mut server, second, PLAIN);
    assert_eq!(
        notices(&server, &fx),
        [
            (taker(first), Displaced, taker(second), true),
            (taker(first), TypingLost, taker(second), false),
            (taker(second), TypingGained, taker(second), true)
        ]
    );
    assert!(release(&mut server, first, dropped).is_none());
    assert!(release(&mut server, second, id).is_some());
    assert_eq!(typed(&mut server), [app.id; 2]);
}

#[test]
fn an_id_is_released_once_and_by_its_own_connection() {
    let (mut server, app, extra, other) = three_apps();
    let (id, _) = take(&mut server, extra, RESUMES);
    // Apple's server lets anyone release it.
    for client in [app, other] {
        assert!(release(&mut server, client, id).is_none());
    }
    assert!(release(&mut server, extra, KeyFocusId(id.0 + 1)).is_none());
    assert_eq!(server.key_focus_taker(), Some(extra.id));
    assert!(release(&mut server, extra, id).is_some());
    assert!(release(&mut server, extra, id).is_none());
}

#[test]
fn a_connection_has_the_keys_until_its_last_id_is_released() {
    let (mut server, app, extra, _) = three_apps();
    let (first, _) = take(&mut server, extra, NOT_TYPING);
    let (second, fx) = take(&mut server, extra, PLAIN);
    assert_eq!(second, KeyFocusId(first.0 + 1));
    assert_eq!(server.key_focus_count(extra.id), 2);
    // The second only moves the typing focus.
    let gained = (taker(extra), TypingGained, taker(extra), true);
    assert_eq!(
        notices(&server, &fx),
        [(front(app), TypingLost, taker(extra), false), gained]
    );
    let fx = release(&mut server, extra, second).expect("released");
    assert_eq!(
        notices(&server, &fx),
        [
            (taker(extra), TypingLost, front(app), false),
            (front(app), TypingGained, front(app), true)
        ]
    );
    assert_eq!(typed(&mut server), [extra.id; 2]);
    let fx = release(&mut server, extra, first).expect("released");
    assert_eq!(
        notices(&server, &fx),
        [(front(app), Returned, front(app), true)]
    );
    assert_eq!(server.key_focus_count(extra.id), 0);
}

#[test]
fn a_connection_that_closes_releases_what_it_took() {
    let (mut server, app, first, second) = three_apps();
    let _ = take(&mut server, first, RESUMES);
    let _ = take(&mut server, second, RESUMES);
    // One below the head goes without a word: it had neither the keys nor the typing focus.
    let fx = server.disconnect(first.id);
    assert_eq!(notices(&server, &fx), []);
    let fx = server.disconnect(second.id);
    assert_eq!(
        notices(&server, &fx),
        [(front(app), Returned, front(app), true)]
    );
    assert_eq!(typed(&mut server), [app.id; 2]);
}

#[test]
fn a_new_front_app_takes_the_keys_back_unless_the_head_persists() {
    let (mut server, app, first, second) = three_apps();
    let activate = |server: &mut Server, client: Client| {
        request_front(server, client, client.pid, FrontOptions::empty())
    };
    let other = connect(&mut server, 10);
    let _ = take(&mut server, first, RESUMES);
    let _ = take(&mut server, second, RESUMES);
    let fx = activate(&mut server, other);
    assert_eq!(
        notices(&server, &fx),
        [
            (taker(second), Displaced, front(other), true),
            (front(other), Returned, front(other), true)
        ]
    );
    assert_eq!(server.key_focus_count(first.id), 0);
    assert_eq!(server.key_focus_taker(), None);

    // One that persists stops it below the head, and keeps everything as the head.
    let (id, _) = take(&mut server, first, PERSISTS | RESUMES);
    let _ = take(&mut server, second, RESUMES);
    let fx = activate(&mut server, app);
    assert_eq!(
        notices(&server, &fx),
        [
            (taker(second), Displaced, taker(first), true),
            (taker(first), Returned, taker(first), true)
        ]
    );
    let fx = activate(&mut server, other);
    assert_eq!(notices(&server, &fx), []);
    assert_eq!(typed(&mut server), [first.id; 2]);
    assert!(release(&mut server, first, id).is_some());
}

#[test]
fn a_left_press_in_another_processs_window_ends_it() {
    let (mut server, _, app, _, _) = two_apps();
    let extra = connect(&mut server, 30);
    let level = WindowLevel::PopUpMenu;
    let _ = add_window_quietly(&mut server, extra, "menu", level, rect(600, 100, 50, 50));
    let press = |server: &mut Server, x, button: MouseButton| {
        let _ = move_pointer(server, x, 120, at(1));
        let code = button.evdev();
        let fx = server.input(Input::Button { code, down: true }, at(2));
        let _ = server.input(Input::Button { code, down: false }, at(3));
        notices(server, &fx)
    };
    let _ = take(&mut server, extra, RESUMES);
    // Its own window, no window and another button change nothing.
    assert_eq!(press(&mut server, 620, MouseButton::Left), []);
    assert_eq!(press(&mut server, 900, MouseButton::Left), []);
    assert_eq!(press(&mut server, 150, MouseButton::Right), []);
    assert_eq!(server.key_focus_taker(), Some(extra.id));
    let ended = [
        (taker(extra), Displaced, front(app), true),
        (front(app), Returned, front(app), true),
    ];
    assert_eq!(press(&mut server, 250, MouseButton::Left), ended);
    assert_eq!(server.key_focus_taker(), None);

    // The menu bar is another app's as well.
    let _ = take(&mut server, extra, RESUMES);
    let _ = move_pointer(&mut server, 300, 5, at(4));
    let fx = server.input(left(true), at(5));
    assert_eq!(notices(&server, &fx), ended);
    let _ = server.input(left(false), at(6));

    let _ = take(&mut server, extra, PERSISTS);
    assert_eq!(press(&mut server, 250, MouseButton::Left), []);
}

#[test]
fn a_press_in_a_window_that_does_not_activate_leaves_the_keys() {
    for tag in [
        WindowTags::AVOIDS_ACTIVATION,
        WindowTags::PREVENTS_ACTIVATION,
    ] {
        let (mut server, _, _, _, window) = two_apps();
        let extra = connect(&mut server, 30);
        set_tags(&mut server, window, tag);
        let _ = take(&mut server, extra, RESUMES);
        let _ = move_pointer(&mut server, 250, 120, at(1));
        let fx = server.input(left(true), at(2));
        assert_eq!(notices(&server, &fx), []);
        assert_eq!(server.key_focus_taker(), Some(extra.id));
    }
}

#[test]
fn a_keys_release_goes_where_its_press_went() {
    let (mut server, app, extra, _) = three_apps();
    let press = server.input(key_event(KEY_A, true), at(1));
    assert_eq!(events_to(&press, app.id).len(), 1);
    let (mut id, _) = take(&mut server, extra, RESUMES);
    let up = server.input(key_event(KEY_A, false), at(2));
    assert_eq!(events_to(&up, app.id).len(), 1);
    assert_eq!(events_to(&up, extra.id).len(), 0);
    // And the other way round, also when the release is a synthetic one.
    for lift in [key_event(KEY_A, false), Input::ReleaseAll] {
        let _ = server.input(key_event(KEY_A, true), at(3));
        assert!(release(&mut server, extra, id).is_some());
        let up = server.input(lift, at(4));
        assert_eq!(events_to(&up, extra.id).len(), 1);
        assert_eq!(events_to(&up, app.id).len(), 0);
        id = take(&mut server, extra, RESUMES).0;
    }
}

#[test]
fn a_taker_goes_before_a_clicked_panel_that_has_the_keys() {
    let (mut server, _, app, _, window) = two_apps();
    let panel = connect(&mut server, 30);
    let extra = connect(&mut server, 40);
    let level = WindowLevel::Floating;
    let key = add_window_quietly(&mut server, panel, "panel", level, rect(600, 100, 50, 50));
    set_tags(&mut server, key, WindowTags::PREVENTS_ACTIVATION);
    let _ = move_pointer(&mut server, 620, 120, at(1));
    let _ = server.input(left(true), at(2));
    let _ = server.input(left(false), at(3));
    assert_eq!(typed(&mut server), [panel.id; 2]);
    let (id, _) = take(&mut server, extra, RESUMES);
    assert_eq!(typed(&mut server), [extra.id; 2]);
    assert!(release(&mut server, extra, id).is_some());
    assert_eq!(typed(&mut server), [panel.id; 2]);
    assert_eq!((server.active_pid(), window.0), (Some(app.pid), app.pid));
}
