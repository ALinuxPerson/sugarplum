//! The connection-level routines: structural regions, and what a connection keeps and how much.

use euclid::{point2, size2};
use sugarplum_ipc::ServerMessage;
use sugarplum_models::{
    ConnectionId, ContextId, Pid, PortHandle, PortKind, StructuralRegionId, StructuralRegionType,
    SymbolicHotKey, UpdateSeed, WindowBox, WindowId,
};
use sugarplum_skylight_protocol::connection::{
    AddStructuralRegionOfType, CursorImage, DisableUpdateForConnection, IsCursorRegistered,
    ReenableUpdateForConnectionSync, RegisterCursorImages,
};
use sugarplum_skylight_protocol::formats::region::Region;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::window::TerminateWindow;
use sugarplum_windowserver_base::{Outgoing, WindowServer, limits};

use crate::support::{
    NoPixels, ask, client_with_window, connect, region, region_of_bands, register_application,
    reply, reserve, retcode, send, server, status, window_region, word, words_reply,
};

/// Send a request that has no reply port, as the relay forwards it (token 0): nothing comes back.
fn tell(server: &mut WindowServer<NoPixels>, client: ConnectionId, pid: u32, request: &[u8]) {
    let fx = send(server, client, pid, 0, PortKind::Connection, request);
    assert!(fx.deliveries.is_empty());
}

fn add_region(
    server: &mut WindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
    wid: WindowId,
    id: u64,
) {
    let request = region(id, wid, window_region(10, 10));
    tell(server, client, pid, &RequestMessage::encode(&request));
}

#[test]
fn structural_regions_need_a_reserved_id_and_the_senders_window_and_die_with_their_window() {
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1700);
    let (other, other_wid) = client_with_window(&mut server, 1701);
    let range = reserve(&mut server, client, 1700, 100);
    let first = u64::from(word(&range, 12)) | (u64::from(word(&range, 16)) << 32);
    let other_range = reserve(&mut server, other, 1701, 100);
    let other_first = u64::from(word(&other_range, 12)) | (u64::from(word(&other_range, 16)) << 32);
    assert!(other_first >= first + 100, "ranges do not overlap");
    let count = |server: &WindowServer<NoPixels>| server.structural_regions().count();
    // An id inside the range, on the sender's window, and in a layer context without a window: kept.
    add_region(&mut server, client, 1700, wid, first);
    let in_context = AddStructuralRegionOfType {
        layer_context: ContextId(0x75ec_ef90),
        ..region(first + 1, WindowId::NONE, window_region(10, 10))
    };
    tell(&mut server, client, 1700, &in_context.encode());
    assert_eq!(count(&server), 2);
    // An id outside every reserved range, one in another connection's range, and another connection's window: refused.
    add_region(&mut server, client, 1700, wid, first + 100);
    add_region(&mut server, client, 1700, wid, other_first);
    add_region(&mut server, client, 1700, other_wid, first + 2);
    assert_eq!(count(&server), 2);
    // The other connection cannot overwrite the first one's region with its own: the id is not in its range.
    add_region(&mut server, other, 1701, other_wid, first);
    assert!(
        server
            .structural_regions()
            .all(|(_, region)| region.owner == client)
    );
    // A region goes with its window and the rest with the connection.
    assert_eq!(
        status(&mut server, client, 1700, &TerminateWindow { wid }),
        0
    );
    assert_eq!(
        count(&server),
        1,
        "only the region without a window is left"
    );
    let _ = server.disconnect(client);
    assert_eq!(count(&server), 0);
}

#[test]
fn a_tracking_regions_pressure_configuration_is_checked_and_always_answered() {
    use sugarplum_skylight_protocol::connection::TrackingRegionSetForceConfig;
    use sugarplum_skylight_protocol::formats::plist::{Dictionary, Plist, Value};
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1750);
    let (other, _) = client_with_window(&mut server, 1751);
    let range = reserve(&mut server, client, 1750, 10);
    let id = u64::from(word(&range, 12));
    add_region(&mut server, client, 1750, wid, id);
    // A second connection of the first process.
    let sibling = connect(&mut server, 1750, "com.apple.calculator");

    let behavior = Dictionary::from_iter([("BehaviorID", 4)]);
    let configuration = Plist::write(&Value::Dictionary(Dictionary::from_iter([
        ("Version", Value::from(1)),
        ("Behaviors", Value::Array(vec![behavior.into()])),
    ])));
    let set = |server: &mut _, client, pid, id, configuration: &Plist| {
        let request = TrackingRegionSetForceConfig {
            id: sugarplum_models::StructuralRegionId(id),
            configuration: configuration.clone().into(),
        };
        // The client waits for the status for as long as it takes.
        let answer = ask(server, client, pid, 40, &RequestMessage::encode(&request));
        assert_eq!(answer.len(), 36);
        assert_eq!(answer[20..24], 29702i32.to_le_bytes());
        retcode(&answer)
    };
    let (none, unreadable) = (Plist::default(), Plist::from_static(b"not a plist"));
    let before: Vec<_> = server
        .structural_regions()
        .map(|(id, region)| (id, region.clone()))
        .collect();
    for (client, pid) in [(client, 1750), (sibling, 1750)] {
        assert_eq!(set(&mut server, client, pid, id, &configuration), 0);
        assert_eq!(
            set(&mut server, client, pid, id, &none),
            0,
            "none removes it"
        );
        assert_eq!(set(&mut server, client, pid, id, &unreadable), 1000);
    }
    // The region is looked up before its owner, and the owner before the configuration.
    assert_eq!(set(&mut server, other, 1751, id, &unreadable), 1010);
    assert_eq!(set(&mut server, other, 1751, id + 1, &unreadable), 1001);
    assert_eq!(set(&mut server, client, 1750, id | 1 << 32, &none), 1001);
    // Nothing is kept of it.
    assert!(
        server
            .structural_regions()
            .eq(before.iter().map(|(id, region)| (*id, region)))
    );
}

#[test]
fn reserved_ranges_and_regions_are_bounded() {
    use sugarplum_windowserver_base::limits::{
        MAX_RESERVED_STRUCTURAL_IDS, MAX_STRUCTURAL_REGIONS_PER_CONNECTION,
    };
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1800);
    let answer = reserve(
        &mut server,
        client,
        1800,
        MAX_RESERVED_STRUCTURAL_IDS as u32 + 1,
    );
    assert_eq!((answer.len(), retcode(&answer)), (36, 1000));
    let answer = reserve(
        &mut server,
        client,
        1800,
        MAX_RESERVED_STRUCTURAL_IDS as u32,
    );
    assert_eq!(retcode(&answer), 0);
    let first = u64::from(word(&answer, 12));
    let again = reserve(&mut server, client, 1800, 1);
    assert_eq!(
        retcode(&again),
        1000,
        "the connection has reserved all it may"
    );
    for index in 0..MAX_STRUCTURAL_REGIONS_PER_CONNECTION as u64 + 10 {
        add_region(&mut server, client, 1800, wid, first + index);
    }
    assert_eq!(
        server.structural_regions().count(),
        MAX_STRUCTURAL_REGIONS_PER_CONNECTION
    );
}

#[test]
fn connection_state_is_bounded_and_keyed() {
    use sugarplum_skylight_protocol::connection::{
        GetConnectionProperty, SetConnectionProperty, SetKeyTranslationTable,
        SetSymbolicHotKeyWithOption,
    };
    use sugarplum_windowserver_base::limits::{MAX_CONNECTION_PROPERTIES, MAX_KEY_TABLE_BYTES};
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 2000);
    // Hot keys are kept by hot key id: the same id three times is one entry holding the last option.
    for option in 0..3 {
        let hot = SetSymbolicHotKeyWithOption {
            kind: 2,
            zero: 0,
            hot_key: SymbolicHotKey(0xa3),
            option,
        };
        assert_eq!(
            retcode(&ask(
                &mut server,
                client,
                2000,
                50,
                &RequestMessage::encode(&hot)
            )),
            0
        );
    }
    let held = server.app_connection(client).unwrap();
    assert_eq!(held.hot_keys.len(), 1);
    assert_eq!(
        held.hot_keys[&SymbolicHotKey(0xa3)],
        SetSymbolicHotKeyWithOption {
            kind: 2,
            zero: 0,
            hot_key: SymbolicHotKey(0xa3),
            option: 2,
        }
    );
    // The connection's own id only.
    let own = client;
    let property = |cid: ConnectionId, key: &str| SetConnectionProperty {
        cid,
        key: key.into(),
        plist: vec![1, 2, 3].into(),
    };
    assert_eq!(
        retcode(&ask(
            &mut server,
            client,
            2000,
            51,
            &RequestMessage::encode(&property(own, "a"))
        )),
        0
    );
    let foreign = ask(
        &mut server,
        client,
        2000,
        52,
        &RequestMessage::encode(&property(ConnectionId(own.0 + 1), "b")),
    );
    assert_eq!((foreign.len(), retcode(&foreign)), (36, 1000));
    let get = |cid: ConnectionId, name: &str| GetConnectionProperty {
        cid,
        name: name.into(),
    };
    let answer = ask(
        &mut server,
        client,
        2000,
        53,
        &RequestMessage::encode(&get(ConnectionId(own.0 + 1), "a")),
    );
    assert_eq!((answer.len(), retcode(&answer)), (36, 1000));
    assert_ne!(
        retcode(&ask(
            &mut server,
            client,
            2000,
            54,
            &RequestMessage::encode(&get(own, "a"))
        )),
        1000
    );
    for index in 0..MAX_CONNECTION_PROPERTIES {
        let _ = ask(
            &mut server,
            client,
            2000,
            55,
            &RequestMessage::encode(&property(own, &format!("k{index}"))),
        );
    }
    let answer = ask(
        &mut server,
        client,
        2000,
        56,
        &RequestMessage::encode(&property(own, "one more")),
    );
    assert_eq!(retcode(&answer), 1000);
    // The key translation table has a size limit.
    let table = |len| SetKeyTranslationTable {
        table: vec![0; len],
    };
    assert_eq!(
        retcode(&ask(
            &mut server,
            client,
            2000,
            57,
            &RequestMessage::encode(&table(5032))
        )),
        0
    );
    assert_eq!(
        retcode(&ask(
            &mut server,
            client,
            2000,
            58,
            &RequestMessage::encode(&table(MAX_KEY_TABLE_BYTES + 1))
        )),
        1000
    );
}

#[test]
fn show_hide_requests_are_queued_only_for_an_application_and_only_so_many() {
    use sugarplum_skylight_protocol::connection::AppShowHideOp;
    use sugarplum_skylight_protocol::session::CreateApplication;
    use sugarplum_windowserver_base::limits::MAX_SERVICE_REQUESTS_PER_TARGET;
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 2100);
    let create = CreateApplication {
        psn: sugarplum_models::ProcessSerialNumber {
            high: 0,
            low: 0x2f02f,
        },
        pid: Pid(2100),
        name: "Calculator".into(),
        constants: [sugarplum_skylight_protocol::session::Word(0); 3],
        trailer: [sugarplum_skylight_protocol::session::Word(0); 3],
    };
    assert_eq!(
        retcode(&ask(
            &mut server,
            client,
            2100,
            60,
            &RequestMessage::encode(&create)
        )),
        0
    );
    let hide = |low| AppShowHideOp {
        op: 7,
        psn: sugarplum_models::ProcessSerialNumber { high: 0, low },
    };
    tell(
        &mut server,
        client,
        2100,
        &RequestMessage::encode(&hide(0x999)),
    );
    assert!(
        server
            .app_connection(client)
            .unwrap()
            .service_requests
            .is_empty(),
        "no application has that psn"
    );
    for _ in 0..MAX_SERVICE_REQUESTS_PER_TARGET + 5 {
        tell(
            &mut server,
            client,
            2100,
            &RequestMessage::encode(&hide(0x2f02f)),
        );
    }
    assert_eq!(
        server
            .app_connection(client)
            .unwrap()
            .service_requests
            .len(),
        MAX_SERVICE_REQUESTS_PER_TARGET
    );
}

#[test]
fn a_show_or_hide_operation_reaches_the_target_as_big_sur_changes_it() {
    use sugarplum_skylight_protocol::connection::{AppShowHideOp, DequeueHideOrShowServiceReq};
    use sugarplum_skylight_protocol::session::{CreateApplication, Word};
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 2150);
    let psn = sugarplum_models::ProcessSerialNumber {
        high: 0,
        low: 0x2f02f,
    };
    let create = CreateApplication {
        psn,
        pid: Pid(2150),
        name: "TextEdit".into(),
        constants: [Word(0); 3],
        trailer: [Word(0); 3],
    };
    let mut call = |payload: Vec<u8>| {
        reply(&send(
            &mut server,
            client,
            2150,
            61,
            PortKind::Connection,
            &payload,
        ))
    };
    assert_eq!(retcode(&call(create.encode())), 0);
    // 7 and 2 are the operations of the recordings; 5 is in none and passes as it is.
    for (asked, delivered) in [(7, 3), (2, 2), (5, 5)] {
        // The request has a reply port in every sample: it is answered, with a status.
        let answer = call(AppShowHideOp { op: asked, psn }.encode());
        assert_eq!((answer.len(), retcode(&answer)), (36, 0));
        let next = call(DequeueHideOrShowServiceReq.encode());
        assert_eq!(
            (word(&next, 12), word(&next, 20), word(&next, 24)),
            (delivered, 0, 0x2f02f),
            "operation {asked}"
        );
    }
}

#[test]
fn the_cursors_the_recordings_always_find_are_registered_from_the_start() {
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 2160);
    for (name, registered) in [
        ("com.apple.coregraphics.Arrow", 1),
        ("com.apple.coregraphics.IBeam", 1),
        ("com.apple.cursor.34", 0),
    ] {
        let request = IsCursorRegistered { name: name.into() };
        let answer = ask(
            &mut server,
            client,
            2160,
            62,
            &RequestMessage::encode(&request),
        );
        assert_eq!(word(&answer, 12) & 0xff, registered, "{name}");
    }
}

/// An app's thread waits on the semaphore of each `ReenableUpdateForConnectionSync`, for a second if nobody signals it.
#[test]
fn reenabling_updates_signals_the_clients_semaphore_once() {
    let mut server = server();
    let clients = [(41, 7), (42, 8)].map(|(pid, handle)| {
        let client = connect(&mut server, pid, "com.apple.calculator");
        (client, pid, PortHandle(handle))
    });
    let held_back = |server: &WindowServer<NoPixels>, client| {
        server.app_connection(client).unwrap().updates_disabled
    };
    // Every delivery, as who it is for and the handle to signal: the requests are one-way, so nothing else is sent.
    let signals = |fx: &Outgoing| -> Vec<_> {
        fx.deliveries
            .iter()
            .map(|delivery| match delivery.message {
                ServerMessage::MachSignal { port } => (delivery.to, port),
                ref other => panic!("{other:?}"),
            })
            .collect()
    };
    let disable = RequestMessage::encode(&DisableUpdateForConnection { count: 1 });
    let reenable = |semaphore| {
        RequestMessage::encode(&ReenableUpdateForConnectionSync {
            coalescing_port: PortHandle::NULL,
            semaphore,
            seed: UpdateSeed(1),
        })
    };
    let port = PortKind::Connection;
    for (client, pid, semaphore) in clients {
        for _ in 0..2 {
            let fx = send(&mut server, client, pid, 0, port, &disable);
            assert!(signals(&fx).is_empty());
        }
        // Each request has its own signal, also while the client still holds updates back.
        for left in [1, 0] {
            let fx = send(&mut server, client, pid, 0, port, &reenable(semaphore));
            assert_eq!(signals(&fx), [(client, semaphore)]);
            assert_eq!(held_back(&server, client), left);
        }
        // And one that ends nothing: the client waits all the same.
        let fx = send(&mut server, client, pid, 0, port, &reenable(semaphore));
        assert_eq!(signals(&fx), [(client, semaphore)]);
        // Without a semaphore the updates are on again and nobody is signalled.
        let _ = send(&mut server, client, pid, 0, port, &disable);
        let fx = send(
            &mut server,
            client,
            pid,
            0,
            port,
            &reenable(PortHandle::NULL),
        );
        assert!(signals(&fx).is_empty());
        assert_eq!(held_back(&server, client), 0);
    }
}

/// Whether a client is told that a cursor name is registered.
fn cursor_is_registered(
    server: &mut WindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
    name: &str,
) -> bool {
    let request = IsCursorRegistered { name: name.into() }.encode();
    word(&ask(server, client, pid, 62, &request), 12) & 0xff != 0
}

/// A request to register a cursor of one pixel.
fn cursor(name: &str, for_session: bool, make_current: bool) -> Vec<u8> {
    RegisterCursorImages {
        name: name.into(),
        for_session,
        make_current,
        size: size2(1.0, 1.0),
        hot_spot: point2(0.0, 0.0),
        frames: 1,
        frame_duration: 0.0,
        images: vec![CursorImage {
            width: 1,
            height: 1,
            first: 0,
            count: 1,
        }],
        pixels: vec![0; 4],
    }
    .encode()
}

#[test]
fn a_registered_cursor_is_known_to_the_session_or_to_its_connection() {
    let mut server = server();
    let dock = connect(&mut server, 50, "com.apple.dock");
    let text_edit = connect(&mut server, 51, "com.apple.TextEdit");
    // The status and the seed, which goes up with each cursor that is taken at once.
    for (name, for_session, make_current, seed) in [
        ("shared", true, true, 1),
        ("own", false, false, 1),
        ("shared", true, true, 2),
        ("", true, true, 3),
    ] {
        let request = cursor(name, for_session, make_current);
        let reply = ask(&mut server, dock, 50, 5, &request);
        assert_eq!((reply.len(), retcode(&reply)), (40, 0), "{name}");
        assert_eq!(word(&reply, 12), seed, "{name}");
        let current = &server.app_connection(dock).unwrap().current_cursor;
        let want = (!name.is_empty()).then_some("shared");
        assert_eq!(current.as_deref(), want, "after {name:?}");
    }
    for (client, pid, name, known) in [
        (dock, 50, "shared", true),
        (dock, 50, "own", true),
        (text_edit, 51, "shared", true),
        (text_edit, 51, "own", false),
        (dock, 50, "", false),
    ] {
        let registered = cursor_is_registered(&mut server, client, pid, name);
        assert_eq!(registered, known, "{name:?} for {pid}");
    }
    let _ = server.disconnect(dock);
    assert!(cursor_is_registered(&mut server, text_edit, 51, "shared"));
}

#[test]
fn a_connection_registers_a_limited_number_of_cursors() {
    let mut server = server();
    let client = connect(&mut server, 50, "com.apple.dock");
    let mut register = |name: &str, for_session| {
        let request = cursor(name, for_session, false);
        retcode(&ask(&mut server, client, 50, 5, &request))
    };
    for (for_session, max) in [
        (true, limits::MAX_SESSION_CURSORS),
        (false, limits::MAX_CURSORS_PER_CONNECTION),
    ] {
        for number in 0..max {
            assert_eq!(register(&number.to_string(), for_session), 0);
        }
        assert_eq!(register("one more", for_session), 1000);
        assert_eq!(register("0", for_session), 0, "a name it has");
    }
}

#[test]
fn ids_and_show_or_hide_requests_are_answered_with_these_whole_messages() {
    use sugarplum_models::{ColorSpaceId, ProcessSerialNumber};
    use sugarplum_skylight_protocol::connection::{
        AppShowHideOp, DequeueHideOrShowServiceReq, RegisterColorSpace,
        ReserveStructuralRegionIDRange, recorded_color_space,
    };
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 2170);
    let color_space = recorded_color_space(ColorSpaceId(0x7ba0_6ee3)).unwrap();
    let register = RegisterColorSpace { color_space }.encode();
    let fx = send(&mut server, client, 2170, 5, PortKind::Session, &register);
    let expected = words_reply::<RegisterColorSpace>(&[0x7ba0_6ee3]);
    assert_eq!(reply(&fx), expected);
    for first in [1, 1001] {
        let expected = words_reply::<ReserveStructuralRegionIDRange>(&[first, 0]);
        assert_eq!(reserve(&mut server, client, 2170, 1000), expected);
    }
    let psn = ProcessSerialNumber {
        high: 0,
        low: 0x2f02f,
    };
    register_application(&mut server, client, 2170, psn);
    let mut ask = |request: Vec<u8>| ask(&mut server, client, 2170, 5, &request);
    let nothing = words_reply::<DequeueHideOrShowServiceReq>(&[0; 4]);
    assert_eq!(ask(DequeueHideOrShowServiceReq.encode()), nothing);
    for (op, words) in [(7, [3, 1, 0, 0x2f02f]), (2, [2, 2, 0, 0x2f02f])] {
        ask(AppShowHideOp { op, psn }.encode());
        let expected = words_reply::<DequeueHideOrShowServiceReq>(&words);
        assert_eq!(ask(DequeueHideOrShowServiceReq.encode()), expected);
    }
    assert_eq!(ask(DequeueHideOrShowServiceReq.encode()), nothing);
}

/// Add regions with the ids of the connection's one range, and expect a status for each. Requests are changed to have the
/// next id, so that none is refused for one that was used.
struct Regions {
    server: WindowServer<NoPixels>,
    next_id: u64,
}

impl Regions {
    /// Expect this status, and that only a region that is not refused is stored.
    #[track_caller]
    fn add(
        &mut self,
        client: ConnectionId,
        pid: u32,
        request: AddStructuralRegionOfType,
        code: i32,
    ) {
        let stored = self.server.structural_regions().count();
        let request = request.encode();
        let answer = ask(&mut self.server, client, pid, 5, &request);
        assert_eq!((answer.len(), retcode(&answer)), (36, code));
        let added = usize::from(code == 0);
        assert_eq!(self.server.structural_regions().count(), stored + added);
    }

    /// The same for the next id.
    #[track_caller]
    fn next(&mut self, client: ConnectionId, request: AddStructuralRegionOfType, code: i32) {
        let id = StructuralRegionId(self.next_id);
        self.next_id += 1;
        self.add(
            client,
            1850,
            AddStructuralRegionOfType { id, ..request },
            code,
        );
    }
}

#[test]
fn a_structural_region_is_refused_with_big_surs_statuses_in_its_order() {
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1850);
    let (other, foreign) = client_with_window(&mut server, 1851);
    let sibling = connect(&mut server, 1850, "com.apple.calculator");
    let first = u64::from(word(&reserve(&mut server, client, 1850, 100), 12));
    let others = u64::from(word(&reserve(&mut server, other, 1851, 10), 12));
    let siblings = u64::from(word(&reserve(&mut server, sibling, 1850, 10), 12));
    let mut regions = Regions {
        server,
        next_id: first,
    };
    let empty = || Region::from_box(WindowBox::zero());
    let large = || region_of_bands(limits::MAX_BLOB_BYTES as i32 / 16);
    let on = |wid| region(0, wid, window_region(10, 10));
    let inside = |parent, wid| AddStructuralRegionOfType {
        parent: StructuralRegionId(parent),
        ..on(wid)
    };
    let in_context = |wid| AddStructuralRegionOfType {
        layer_context: ContextId(9),
        ..on(wid)
    };
    let none = WindowId(0xffff);
    regions.next(client, on(wid), 0);
    regions.add(other, 1851, region(others, foreign, window_region(9, 9)), 0);

    // An id outside the range, and one that was used, come before all else.
    let everything_wrong = |id| AddStructuralRegionOfType {
        kind: StructuralRegionType::Other(2),
        ..region(id, none, empty())
    };
    regions.add(client, 1850, everything_wrong(first + 100), 1001);
    regions.add(client, 1850, everything_wrong(first), 1001);
    // Then the type, and then being in two places.
    let both = |kind| AddStructuralRegionOfType {
        kind,
        parent: StructuralRegionId(others),
        ..in_context(none)
    };
    regions.next(client, both(StructuralRegionType::Other(2)), 1008);
    regions.next(client, both(StructuralRegionType::Structural), 1001);
    // A window that does not exist, none at all, and another process's.
    regions.next(client, on(none), 1010);
    regions.next(client, on(WindowId::NONE), 1010);
    regions.next(client, on(foreign), 1001);
    // A region that does not exist, that is of another window, and that is another process's.
    regions.next(client, inside(first + 99, wid), 1001);
    regions.next(client, inside(first, WindowId::NONE), 1001);
    regions.next(client, inside(others, foreign), 1010);
    // Any layer context, but not with every window.
    regions.next(client, in_context(none), 1010);
    regions.next(client, in_context(foreign), 1001);
    // The place comes before the shape.
    for shape in [Region::default(), empty(), large()] {
        let with = |request| AddStructuralRegionOfType {
            shape: shape.clone(),
            ..request
        };
        regions.next(client, with(on(none)), 1010);
        regions.next(client, with(on(wid)), 1000);
        regions.next(client, with(in_context(WindowId::NONE)), 1000);
    }

    // What is accepted is kept as it was sent, also in a region that another connection of the process added.
    let next = regions.next_id;
    for request in [
        inside(first, wid),
        in_context(WindowId::NONE),
        in_context(wid),
    ] {
        regions.next(client, request, 0);
    }
    let of_sibling = AddStructuralRegionOfType {
        id: StructuralRegionId(siblings),
        ..inside(first, wid)
    };
    regions.add(sibling, 1850, of_sibling, 0);
    let kept = regions.server.structural_regions();
    let kept = kept.filter(|(id, _)| (next..next + 3).contains(&id.0));
    let kept: Vec<_> = kept
        .map(|(_, region)| (region.parent.0, region.layer_context.0, region.wid))
        .collect();
    assert_eq!(kept, [(first, 0, wid), (0, 9, WindowId::NONE), (0, 9, wid)]);
}

#[test]
fn an_id_of_a_structural_region_is_used_up_by_the_first_request_with_it() {
    use sugarplum_skylight_protocol::connection::RemoveStructuralRegion;
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1860);
    let most = limits::MAX_STRUCTURAL_REGIONS_PER_CONNECTION as u64;
    let first = u64::from(word(
        &reserve(&mut server, client, 1860, most as u32 + 9),
        12,
    ));
    let add = |server: &mut _, id, wid| {
        status(
            server,
            client,
            1860,
            &region(id, wid, window_region(10, 10)),
        )
    };
    // A refused region uses its id, and so does one that is removed.
    assert_eq!(add(&mut server, first, WindowId(0xffff)), 1010);
    assert_eq!(add(&mut server, first, wid), 1001);
    let id = StructuralRegionId(first + 1);
    assert_eq!(add(&mut server, id.0, wid), 0);
    tell(
        &mut server,
        client,
        1860,
        &RemoveStructuralRegion { id }.encode(),
    );
    assert_eq!(server.structural_regions().count(), 0);
    assert_eq!(add(&mut server, id.0, wid), 1001);
    // Up to the limit, and one more.
    for index in 0..most {
        assert_eq!(add(&mut server, first + 2 + index, wid), 0);
    }
    assert_eq!(add(&mut server, first + 2 + most, wid), 1000);
    assert_eq!(server.structural_regions().count() as u64, most);
}

#[test]
fn a_show_or_hide_request_is_refused_for_a_full_queue_but_not_for_an_unknown_process() {
    use sugarplum_models::ProcessSerialNumber;
    use sugarplum_skylight_protocol::connection::{AppShowHideOp, DequeueHideOrShowServiceReq};
    use sugarplum_windowserver_base::limits::MAX_SERVICE_REQUESTS_PER_TARGET;
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 2180);
    let process = |low| ProcessSerialNumber { high: 0, low };
    let psn = process(0x2f02f);
    register_application(&mut server, client, 2180, psn);
    let waiting = |server: &WindowServer<NoPixels>| {
        let app = server.app_connection(client).unwrap();
        app.service_requests.len()
    };
    // Big Sur's status for a process that does not exist is 0.
    let unknown = AppShowHideOp {
        op: 2,
        psn: process(0x999),
    };
    assert_eq!(status(&mut server, client, 2180, &unknown), 0);
    assert_eq!(waiting(&server), 0);
    let hide = AppShowHideOp { op: 2, psn };
    for _ in 0..MAX_SERVICE_REQUESTS_PER_TARGET {
        assert_eq!(status(&mut server, client, 2180, &hide), 0);
    }
    assert_eq!(status(&mut server, client, 2180, &hide), -600);
    tell(&mut server, client, 2180, &hide.encode());
    assert_eq!(waiting(&server), MAX_SERVICE_REQUESTS_PER_TARGET);
    // The refused ones took no id: the ids of those that were queued follow each other, also past them.
    let dequeue = |server: &mut _| {
        let next = ask(
            server,
            client,
            2180,
            5,
            &DequeueHideOrShowServiceReq.encode(),
        );
        word(&next, 16)
    };
    assert_eq!(dequeue(&mut server), 1);
    assert_eq!(status(&mut server, client, 2180, &hide), 0);
    for id in 2..=MAX_SERVICE_REQUESTS_PER_TARGET as u32 + 1 {
        assert_eq!(dequeue(&mut server), id);
    }
    assert_eq!(waiting(&server), 0);
}
