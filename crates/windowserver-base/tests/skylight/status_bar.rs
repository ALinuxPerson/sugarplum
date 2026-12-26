//! Status items: where they are, what their apps are told, and the questions about the bar.

use color::AlphaColor;
use sugarplum_models::{
    AppearanceTheme, ConnectionId, DesktopLength, DisplayId, DisplayUuid, MenuBarTitle, PortKind,
    ProcessSerialNumber, SpaceId, StatusItemFlags, StatusItemPriority, StatusItemRegistration,
    WindowId, WindowLevel,
};
use sugarplum_skylight_protocol::connection::event_stream::{FieldId, FieldValue, StreamRecord};
use sugarplum_skylight_protocol::fields::DisplayIdentifier;
use sugarplum_skylight_protocol::menu_bar::{
    GetMenuBarUsesRTLLayoutOnDisplayLegacy, MenuBarExists, MenuBarExistsReply,
};
use sugarplum_skylight_protocol::menu_bar::{
    MenuBar, MenuBarAttributes, MenuBarImage, SetMenuBars,
};
use sugarplum_skylight_protocol::replies::ArrayReply;
use sugarplum_skylight_protocol::routine::{Reply, ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::session::{
    NotifyKind, SetConnectionNotifyInterests, SetFrontProcess, Word,
};
use sugarplum_skylight_protocol::status_bar::{
    CopySystemStatusBarMetrics, PreferredPositionReply, SystemStatusBarGetWindowPreferredPosition,
    status_bar_metrics,
};
use sugarplum_skylight_protocol::transaction::{Operation, OperationList, TransactionCommitAsync};
use sugarplum_windowserver_base::{Outgoing, WindowServer};

use crate::support::{
    NoPixels, ask, client_window, connect, fetch, reply, retcode, send, server, shape_window,
    shaped_client, status, woken,
};

type Server = WindowServer<NoPixels>;

/// The two apps of the recording, and the one that has the menu bar.
const SYSTEM_UI: u32 = 100;
const CONTROL_CENTER: u32 = 200;
const FRONT_APP: u32 = 300;

const fn register(wid: WindowId, registration: StatusItemRegistration) -> Operation {
    Operation::RegisterStatusItem {
        wid,
        display: Some(DisplayIdentifier::Uuid(DisplayUuid::MAIN)),
        registration,
    }
}

fn indexed(index: u32) -> StatusItemRegistration {
    StatusItemRegistration {
        index: Some(index),
        ..StatusItemRegistration::default()
    }
}

fn commit(
    server: &mut Server,
    client: ConnectionId,
    pid: u32,
    operations: &[Operation],
) -> Outgoing {
    let list = OperationList::write(operations);
    let request = TransactionCommitAsync { list }.encode();
    let fx = send(server, client, pid, 5, PortKind::Connection, &request);
    assert_eq!(retcode(&reply(&fx)), 0);
    fx
}

fn x_of(server: &Server, wid: WindowId) -> i32 {
    server.find_window(wid).unwrap().rect().origin.x
}

/// The front app says how much of the bar is free, and whether its titles go from right to left.
fn bar(server: &mut Server, front: ConnectionId, space: i32, rtl: bool) -> Outgoing {
    let title = MenuBarTitle::new(
        euclid::point2(f64::INFINITY, f64::INFINITY),
        euclid::Size2D::zero(),
    );
    let bars = SetMenuBars {
        bars: vec![MenuBar {
            image: MenuBarImage::default(),
            inactive_image: MenuBarImage::default(),
            flags: 2,
            display: DisplayId::MAIN,
            space: SpaceId(0),
            reveal: 1.0,
            reveal_duration: 0.0,
            available_space: Some(DesktopLength::new(space)),
            titles: [title; 2],
        }],
        attributes: MenuBarAttributes {
            full_screen_fill_window: WindowId::NONE,
            full_screen_apple_window: WindowId::NONE,
            filter: 0,
            active_material: -1,
            inactive_material: -1,
            title_material: -1,
            title_tint: AlphaColor::TRANSPARENT,
            hidden_userspace_bar: false,
            rtl,
            increased_contrast: false,
            reduce_transparency: false,
        },
    };
    let port = PortKind::Connection;
    send(server, front, FRONT_APP, 0, port, &bars.encode())
}

/// A client that has the menu bar.
fn front_app(server: &mut Server) -> ConnectionId {
    let front = connect(server, FRONT_APP, "com.apple.calculator");
    let request = SetFrontProcess {
        psn: ProcessSerialNumber::CURRENT_PROCESS,
        options: Word(0),
        window: Word(0),
    };
    assert_eq!(status(server, front, FRONT_APP, &request), 0);
    let _ = bar(server, front, 1280, false);
    front
}

/// What a connection finds in its event stream about its items.
#[derive(Debug, PartialEq)]
enum Told {
    Shown(WindowId),
    Hidden(WindowId),
    /// The window's new place and size.
    Moved(WindowId, [f32; 2], [f32; 2]),
}

fn told(server: &mut Server, client: ConnectionId, pid: u32) -> Vec<Told> {
    let records = fetch(server, client, pid).into_iter();
    records
        .map(|record| match record {
            StreamRecord::Notification(notification) => {
                let wid = WindowId(u32::from_le_bytes(notification.payload.try_into().unwrap()));
                match notification.kind {
                    NotifyKind::STATUS_ITEM_SHOWN => Told::Shown(wid),
                    NotifyKind::STATUS_ITEM_HIDDEN => Told::Hidden(wid),
                    kind => panic!("notification {}", kind.0),
                }
            }
            StreamRecord::Event(event) => {
                let floats = |id| match event.get(id) {
                    Some(FieldValue::Float(values)) => [values[0], values[1]],
                    other => panic!("field {id} is {other:?}"),
                };
                // Everything but the place, the size and the numbers is as in the samples.
                assert_eq!(event.get_int(FieldId::TYPE), Some(13));
                assert_eq!(event.get_int(FieldId::SUBTYPE), Some(4));
                assert_eq!(event.get_int(FieldId::FLAGS), Some(0));
                assert_eq!(event.get_int(FieldId::BACKGROUND), Some(0));
                assert_eq!(event.get_int(FieldId::OWNER_CONNECTION), Some(client.0));
                assert_eq!(floats(FieldId::WINDOW_LOCATION), [0.0, 0.0]);
                let Some(FieldValue::Int(data)) = event.get(FieldId::KIT_DATA) else {
                    panic!("no data words");
                };
                assert_eq!((data.len(), &data[2..]), (15, &[0; 13][..]));
                let size = [data[0], data[1]].map(f32::from_bits);
                assert_eq!(event.get_int(FieldId::WINDOW_HEIGHT), Some(size[1] as u32));
                let wid = WindowId(event.get_int(FieldId::WINDOW).unwrap());
                Told::Moved(wid, floats(FieldId::LOCATION), size)
            }
        })
        .collect()
}

#[test]
fn an_item_that_moves_another_is_heard_of_by_the_owner_of_each_only() {
    let mut server = server();
    let (system_ui, eject) = shaped_client(&mut server, SYSTEM_UI, 38, 24);
    let (control_center, clock) = shaped_client(&mut server, CONTROL_CENTER, 120, 24);
    // Another connection of the first process, which owns no item.
    let sibling = connect(&mut server, SYSTEM_UI, "com.apple.systemuiserver");

    let fx = commit(
        &mut server,
        system_ui,
        SYSTEM_UI,
        &[register(eject, indexed(5))],
    );
    assert_eq!(woken(&fx), [system_ui]);
    let level = server.find_window(eject).unwrap().level();
    assert_eq!(level, WindowLevel::Status);
    assert_eq!(
        told(&mut server, system_ui, SYSTEM_UI),
        [
            Told::Shown(eject),
            Told::Moved(eject, [1242.0, 0.0], [38.0, 24.0])
        ]
    );

    let first = StatusItemRegistration {
        priority: StatusItemPriority(i32::MAX - 10),
        ..indexed(0)
    };
    let fx = commit(
        &mut server,
        control_center,
        CONTROL_CENTER,
        &[register(clock, first)],
    );
    let mut both = woken(&fx);
    both.sort();
    assert_eq!(both, [system_ui, control_center]);
    assert_eq!([clock, eject].map(|wid| x_of(&server, wid)), [1160, 1122]);
    assert_eq!(
        told(&mut server, control_center, CONTROL_CENTER),
        [
            Told::Shown(clock),
            Told::Moved(clock, [1160.0, 0.0], [120.0, 24.0])
        ]
    );
    let moved = [Told::Moved(eject, [1122.0, 0.0], [38.0, 24.0])];
    assert_eq!(told(&mut server, system_ui, SYSTEM_UI), moved);
    assert_eq!(told(&mut server, sibling, SYSTEM_UI), []);

    // Taken out again, the clock leaves its place to the other item.
    let out = Operation::UnregisterStatusItem { wid: clock };
    // Only by its own app.
    let _ = commit(
        &mut server,
        system_ui,
        SYSTEM_UI,
        std::slice::from_ref(&out),
    );
    assert_eq!(x_of(&server, eject), 1122);
    let _ = commit(&mut server, control_center, CONTROL_CENTER, &[out]);
    let moved = [Told::Moved(eject, [1242.0, 0.0], [38.0, 24.0])];
    assert_eq!(told(&mut server, system_ui, SYSTEM_UI), moved);
    assert_eq!(told(&mut server, control_center, CONTROL_CENTER), []);
}

#[test]
fn an_app_hears_that_all_its_items_are_shown_before_it_hears_where_they_are() {
    let mut server = server();
    let (client, one) = shaped_client(&mut server, SYSTEM_UI, 38, 24);
    let two = client_window(&mut server, client, SYSTEM_UI);
    shape_window(&mut server, client, SYSTEM_UI, two, (40, 24));
    let both = [register(one, indexed(0)), register(two, indexed(1))];
    let _ = commit(&mut server, client, SYSTEM_UI, &both);
    assert_eq!(
        told(&mut server, client, SYSTEM_UI),
        [
            Told::Shown(one),
            Told::Shown(two),
            Told::Moved(one, [1242.0, 0.0], [38.0, 24.0]),
            Told::Moved(two, [1202.0, 0.0], [40.0, 24.0]),
        ]
    );
}

#[test]
fn an_app_hears_when_its_item_is_hidden_and_when_it_is_back() {
    let mut server = server();
    let front = front_app(&mut server);
    let (client, loud) = shaped_client(&mut server, SYSTEM_UI, 38, 24);
    let (other, quiet) = shaped_client(&mut server, CONTROL_CENTER, 38, 24);
    let _ = commit(
        &mut server,
        client,
        SYSTEM_UI,
        &[register(loud, indexed(0))],
    );
    let unreported = StatusItemRegistration {
        flags: StatusItemFlags::UNREPORTED,
        ..indexed(1)
    };
    let _ = commit(
        &mut server,
        other,
        CONTROL_CENTER,
        &[register(quiet, unreported)],
    );
    let place = |wid, x| Told::Moved(wid, [x, 0.0], [38.0, 24.0]);
    assert_eq!(
        told(&mut server, client, SYSTEM_UI),
        [Told::Shown(loud), place(loud, 1242.0)]
    );
    assert_eq!(
        told(&mut server, other, CONTROL_CENTER),
        [place(quiet, 1204.0)]
    );

    let fx = bar(&mut server, front, 0, false);
    assert_eq!(woken(&fx), [client]);
    assert_eq!(told(&mut server, client, SYSTEM_UI), [Told::Hidden(loud)]);
    assert_eq!(told(&mut server, other, CONTROL_CENTER), []);

    // An app that asked for other notifications finds this one, but is not woken for it.
    let interests = |kinds: &[u32]| SetConnectionNotifyInterests {
        kinds: kinds.iter().copied().map(NotifyKind).collect(),
    };
    assert_eq!(
        status(&mut server, client, SYSTEM_UI, &interests(&[904])),
        0
    );
    let _ = bar(&mut server, front, 1280, false);
    assert_eq!(told(&mut server, client, SYSTEM_UI).len(), 2);
    assert!(woken(&bar(&mut server, front, 0, false)).is_empty());
    let wanted = NotifyKind::STATUS_ITEM_HIDDEN.0;
    assert_eq!(
        status(&mut server, client, SYSTEM_UI, &interests(&[wanted])),
        0
    );
    assert_eq!(told(&mut server, client, SYSTEM_UI), [Told::Hidden(loud)]);
}

#[test]
fn an_item_has_the_position_it_was_registered_with() {
    let mut server = server();
    let (client, item) = shaped_client(&mut server, SYSTEM_UI, 38, 24);
    let position = |server: &mut Server, wid| {
        let request = SystemStatusBarGetWindowPreferredPosition { wid };
        ask(server, client, SYSTEM_UI, 5, &request.encode())
    };
    let is = |position| PreferredPositionReply { position }.encode();
    // Neither a window that is no item nor one that does not exist has one.
    assert_eq!(retcode(&position(&mut server, item)), 1001);
    assert_eq!(retcode(&position(&mut server, WindowId(9999))), 1001);
    let _ = commit(
        &mut server,
        client,
        SYSTEM_UI,
        &[register(item, indexed(5))],
    );
    assert_eq!(position(&mut server, item), is(None));
    let at = StatusItemRegistration {
        preferred_position: Some(euclid::Length::new(246.0)),
        ..indexed(5)
    };
    // The place of the highlight in the item changes nothing.
    let highlight = Operation::SetSelectedContentFrame {
        wid: item,
        frame: euclid::rect(-2.0, 0.0, 42.0, 24.0),
    };
    let operations = [highlight, register(item, at)];
    let _ = commit(&mut server, client, SYSTEM_UI, &operations);
    assert_eq!(position(&mut server, item), is(at.preferred_position));
}

#[test]
fn the_questions_about_the_bar_are_answered_for_its_one_display() {
    let mut server = server();
    let front = front_app(&mut server);
    let client = connect(&mut server, SYSTEM_UI, "com.apple.systemuiserver");
    let asked = |server: &mut Server, request: &[u8]| ask(server, client, SYSTEM_UI, 5, request);
    let exists = MenuBarExistsReply { exists: true };
    assert_eq!(asked(&mut server, &MenuBarExists.encode()), exists.encode());

    let light = AppearanceTheme::LIGHT;
    let metrics = status_bar_metrics(DisplayUuid::MAIN, &[light], light);
    assert_eq!(
        asked(&mut server, &CopySystemStatusBarMetrics.encode()),
        ArrayReply::<CopySystemStatusBarMetrics>::new(metrics).encode()
    );

    let rtl = |display: &str| {
        let display = DisplayIdentifier::from(display.to_owned());
        GetMenuBarUsesRTLLayoutOnDisplayLegacy { display }.encode()
    };
    let main = rtl(&DisplayUuid::MAIN.to_string());
    let is = |rtl| Reply::<GetMenuBarUsesRTLLayoutOnDisplayLegacy>::payload(&rtl).unwrap();
    assert_eq!(asked(&mut server, &main), is(false));
    let _ = bar(&mut server, front, 1280, true);
    assert_eq!(asked(&mut server, &main), is(true));
    for unknown in ["", "no display", "00000000-0000-0000-0000-000000000001"] {
        assert_eq!(retcode(&asked(&mut server, &rtl(unknown))), 1001);
    }
}
