//! Calculator's recorded window setup, replayed against the server over the Mach path, and a Mach client next to a
//! socket client.
//!
//! The fixture is `fixtures/calculator-windows.txt`: Calculator's window requests from the Big Sur recording
//! `goal27-mig-paired-3` in the relay's forwarded form (`harness/macos-probe/mig-fixture.py`), each with the reply
//! WindowServer built; recorded bytes only, with the requests the recording cut short listed in its header. Only the
//! window id and the connection id are rewritten, from Big Sur's to the ones this server allocates.

use rustc_hash::FxHashMap;
use sugarplum_mig::connection::{
    DisableUpdateForConnection, ReenableUpdateForConnectionSync, SessionUser,
};
use sugarplum_mig::handshake::{ClientFlags, NewConnectionPort};
use sugarplum_mig::message::Message;
use sugarplum_mig::routine::RequestMessage;
use sugarplum_models::{
    BackingType, ColorSpaceId, ConnectionId, DesktopPoint, DesktopRect, DesktopSize, EventMask,
    HostTime, MessageId, Pid, PixelScale, PortHandle, PortKind, Seq, SpaceMask, SpaceType, Stride,
    SymbolicHotKey, UpdateSeed, WindowId, WindowTags,
};
use sugarplum_protocol::{ClientMessage, Header, ServerMessage};
use sugarplum_windowserver_base::{Backings, Config, Effects, WindowKey};
use sugarplum_windowserver_mach::MachWindowServer;

/// Backings with no pixels, that note which windows were unmapped and which discarded (a Mach window's file goes with it).
#[derive(Clone, Default)]
struct NoPixels(std::rc::Rc<std::cell::RefCell<Vec<(&'static str, WindowKey)>>>);

impl Backings for NoPixels {
    fn map(&mut self, _: WindowKey) {}
    fn unmap(&mut self, key: WindowKey) {
        self.0.borrow_mut().push(("unmap", key));
    }
    fn discard(&mut self, key: WindowKey) {
        self.0.borrow_mut().push(("discard", key));
    }
    fn store(&mut self, _: WindowKey, _: sugarplum_models::PixelSize, _: u32, _: &[u8]) {}

    fn pixels(&self, _: WindowKey) -> Option<&[u8]> {
        None
    }
}

fn server() -> MachWindowServer<NoPixels> {
    let config = Config {
        desktop: DesktopSize::new(1280, 800),
        scale: sugarplum_models::DisplayScale::new(1),
        keyboard_layout: "us".to_string(),
        hotkeys: false,
    };
    MachWindowServer::new(config, SessionUser::default(), NoPixels::default())
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|at| u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).unwrap())
        .collect()
}

/// A request as one fixture line gives it: the message id, the forwarded request, the recorded reply.
struct Recorded {
    id: MessageId,
    request: Vec<u8>,
    reply: Vec<u8>,
}

fn fixture() -> Vec<Recorded> {
    include_str!("fixtures/calculator-windows.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let mut fields = line.split(' ');
            let id = MessageId(fields.next().unwrap().parse().unwrap());
            Recorded {
                id,
                request: hex(fields.next().unwrap()),
                reply: hex(fields.next().unwrap_or("")),
            }
        })
        .collect()
}

fn send(
    server: &mut MachWindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
    token: u32,
    port: PortKind,
    payload: &[u8],
) -> Effects {
    let id = Message::parse(payload).unwrap().header.id;
    let message = ClientMessage::MachRequest {
        port,
        msgh_id: id,
        len: payload.len() as u32,
    };
    server.handle(
        client,
        Header {
            pid: Pid(pid),
            seq: Seq(token),
        },
        message,
        payload,
    )
}

/// The Mach reply in the effects.
fn reply(fx: &Effects) -> Vec<u8> {
    let replies: Vec<_> = fx
        .deliveries
        .iter()
        .filter(|delivery| matches!(delivery.message, ServerMessage::MachReply { .. }))
        .collect();
    let [delivery] = replies[..] else {
        panic!("expected one reply in {:?}", fx.deliveries)
    };
    delivery.payload.clone()
}

/// The status of a reply. A failure is always the 36-byte status reply, with the code after the NDR record. A successful
/// reply that returns values has no status word (a complex reply such as `CreateWindow`'s goes from the NDR record straight to
/// its first value), so it counts as 0 here.
fn retcode(reply: &[u8]) -> i32 {
    let message = Message::parse(reply).unwrap();
    if message.header.complex() {
        return 0;
    }
    i32::from_le_bytes(reply[32..36].try_into().unwrap())
}

fn connect(server: &mut MachWindowServer<NoPixels>, pid: u32, bundle: &str) -> ConnectionId {
    let client = server.connect().unwrap();
    let new = NewConnectionPort {
        event_port: PortHandle(3),
        bundle: bundle.into(),
        flags: ClientFlags([0, 0, 1]),
    };
    let fx = send(
        server,
        client,
        pid,
        1,
        PortKind::Session,
        &RequestMessage::encode(&new),
    );
    // `NewConnectionPort`'s reply carries the connection id.
    let answered = reply(&fx);
    assert_eq!(
        Message::parse(&answered).unwrap().body[8..12],
        client.0.to_le_bytes(),
        "the connection is registered under the socket's id"
    );
    client
}

/// Where a routine's body keeps the window id: after the NDR record, except for `SetWindowListTags` (the number of
/// windows first) and `OrderFrontConditionally` (a process serial number first); `None` for the routines that name no
/// window.
const fn window_word(id: MessageId) -> Option<usize> {
    match id.0 {
        29247 | 29593 => Some(12),
        29369 => Some(16),
        // Connection-level routines.
        29408 | 29236 | 29238 | 29409 | 29672 | 29341 | 29343 | 29339 | 29650 | 29448 | 29329
        | 29328 | 29382 | 29381 | 29317 | 29703 | 30023 | 29645 | 29598 | 29599 | 29595 | 29594
        | 29601 | 29426 | 29253 | 29490 => None,
        _ => Some(8),
    }
}

/// Rewrite the window id of a recorded request, which is the first word after the NDR record of its body.
fn with_window(request: &[u8], from: u32, to: WindowId) -> Vec<u8> {
    let message = Message::parse(request).unwrap();
    let Some(word) = window_word(message.header.id) else {
        return request.to_vec();
    };
    let at = message.body.as_ptr() as usize - request.as_ptr() as usize + word;
    let mut bytes = request.to_vec();
    if u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) == from {
        bytes[at..at + 4].copy_from_slice(&to.0.to_le_bytes());
    }
    bytes
}

#[test]
fn calculators_recorded_window_setup_builds_its_windows() {
    const CREATE_WINDOW: MessageId = MessageId(29463);
    let mut server = server();
    let pid = 4321;
    let client = connect(&mut server, pid, "com.apple.calculator");
    // Big Sur's id of each window, by our id, as CreateWindow's reply gives them in the recording.
    let mut ours: FxHashMap<u32, WindowId> = FxHashMap::default();
    let mut created = Vec::new();
    for (token, recorded) in fixture().iter().enumerate() {
        let token = token as u32 + 2;
        // The window id the recorded request names (the word after the NDR record of its body).
        let message = Message::parse(&recorded.request).unwrap();
        let named = window_word(recorded.id).map_or(0, |at| {
            u32::from_le_bytes(message.body[at..at + 4].try_into().unwrap())
        });
        if recorded.id == CREATE_WINDOW {
            let their = Message::parse(&recorded.reply).unwrap();
            let theirs = u32::from_le_bytes(their.body[8..12].try_into().unwrap());
            let fx = send(
                &mut server,
                client,
                pid,
                token,
                PortKind::Connection,
                &recorded.request,
            );
            let ours_reply = reply(&fx);
            let mine = Message::parse(&ours_reply).unwrap();
            let wid = WindowId(u32::from_le_bytes(mine.body[8..12].try_into().unwrap()));
            // The reply's shape is the recorded one: a port descriptor, then the same count of body words.
            assert_eq!(
                mine.header.size, their.header.size,
                "CreateWindow reply size"
            );
            assert_eq!(mine.descriptors.len(), 1);
            assert_eq!(
                mine.body[16..20],
                their.body[16..20],
                "the recorded 0x30007 word"
            );
            assert_eq!(mine.body[24..28], their.body[24..28], "the color space");
            // Memory was made for the window's state page.
            assert!(fx.deliveries.iter().any(|d| matches!(
                d.message,
                ServerMessage::MachMemoryCreate {
                    size: 0x28,
                    access: sugarplum_models::MemoryAccess::ReadWrite,
                    ..
                }
            )));
            ours.insert(theirs, wid);
            created.push(wid);
            continue;
        }
        // The recorded id maps to the window made for it; an id the recording never created is a failure, not a retarget.
        let request = if window_word(recorded.id).is_some() {
            let wid = ours.get(&named).copied().unwrap_or_else(|| {
                panic!(
                    "routine {} names recorded window {named:#x}, which no CreateWindow made",
                    recorded.id
                )
            });
            assert_ne!(wid, WindowId::NONE);
            with_window(&recorded.request, named, wid)
        } else {
            recorded.request.clone()
        };
        // The connection id of `Get`/`SetConnectionProperty` is the sender's own, which is Big Sur's number in the recording
        // and ours here.
        let request = if matches!(recorded.id.0, 29381 | 29382) {
            let message = Message::parse(&request).unwrap();
            let at = message.body.as_ptr() as usize - request.as_ptr() as usize + 8;
            let mut bytes = request.clone();
            bytes[at..at + 4].copy_from_slice(&client.0.to_le_bytes());
            bytes
        } else {
            request
        };
        let fx = send(
            &mut server,
            client,
            pid,
            token,
            PortKind::Connection,
            &request,
        );
        let answered = reply(&fx);
        let their = Message::parse(&recorded.reply).unwrap();
        let mine = Message::parse(&answered).unwrap();
        // Every recorded success is a success here, with a reply of the recorded size.
        assert_eq!(retcode(&answered), 0, "routine {} refused", recorded.id);
        assert_eq!(
            mine.header.size, their.header.size,
            "reply size of routine {}",
            recorded.id
        );
        // Where the same requests must leave the same state, the reply holds the recorded values, not only the recorded size:
        // the shape bounds, level, tags, has-alpha, resolution and ordered-in state of a window.
        if matches!(recorded.id.0, 29213 | 29246 | 29259 | 29262 | 29480 | 29511) {
            // A boolean reply's three padding bytes are stack garbage in the recording (0xaa), so only its value counts.
            let kept = if matches!(recorded.id.0, 29262 | 29511) {
                13
            } else {
                their.body.len()
            };
            let (mut mine, mut their) = (mine.body.to_vec(), their.body.to_vec());
            if recorded.id.0 == 29246 {
                // After request 152 Big Sur's low tag word has 0x400000 set, which no request in the fixture sets and the
                // server does not model: the bit is masked from both, and the rest of the tags must agree.
                for body in [&mut mine, &mut their] {
                    body[14] &= !0x40;
                }
            }
            assert_eq!(
                mine[..kept],
                their[..kept],
                "reply of routine {} after request {}",
                recorded.id,
                token
            );
        }
    }
    assert_eq!(
        created.len(),
        7,
        "Calculator makes seven windows in the recording"
    );
    // The windows exist as windows made through the overlay would: owned, listed, with the last shape set.
    let (list, count) = server.server().window_list();
    assert_eq!(count as usize, created.len());
    let owners: Vec<_> = list["windows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["connection"].as_u64().unwrap())
        .collect();
    assert!(owners.iter().all(|&owner| owner == u64::from(client.0)));
    let sizes: Vec<_> = list["windows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            (
                w["bounds"]["w"].as_u64().unwrap(),
                w["bounds"]["h"].as_u64().unwrap(),
            )
        })
        .collect();
    // The main window is the 232x321 Calculator, shaped by the recording's ShapeWindow, and OrderFrontConditionally
    // ordered it in at the normal level. A window is on screen only once the renderer has imported its pixels
    // (`presented`), which comes with the backing increment: until then the list shows it as off screen.
    let find = |list: &serde_json::Value| {
        list["windows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["bounds"]["w"] == 232 && w["bounds"]["h"] == 321)
            .cloned()
    };
    let main = find(&list).unwrap_or_else(|| panic!("{sizes:?}"));
    assert_eq!(
        (
            main["ordered_in"].as_bool(),
            main["onscreen"].as_bool(),
            main["level"].as_i64()
        ),
        (Some(true), Some(false), Some(0))
    );
    // The frame is the recorded final `GetWindowShapeBounds`: the last move's point and the last shape's size.
    assert_eq!(
        [("x", 840), ("y", 60), ("w", 232), ("h", 321)]
            .map(|(field, value)| main["bounds"][field].as_i64() == Some(value)),
        [true; 4],
        "{main}"
    );
    assert_eq!(main["owner_pid"], pid);
    // The readback library's presenter attaches and commits a buffer of the shaped size; the renderer imports it.
    let main_id = WindowId(main["number"].as_u64().unwrap() as u32);
    let presenting = presenter(&mut server, pid);
    flush(&mut server, presenting, pid, main_id, 232, 321);
    assert!(
        server
            .server()
            .dirty_windows()
            .any(|win| win.wid() == main_id),
        "the frame is waiting for the renderer"
    );
    server.mark_presented((Pid(pid), main_id));
    let (list, _) = server.server().window_list();
    let main = find(&list).unwrap();
    assert_eq!(
        (main["ordered_in"].as_bool(), main["onscreen"].as_bool()),
        (Some(true), Some(true))
    );
    assert_eq!(
        list["windows"][0]["number"], main["number"],
        "the ordered-in window is the front one: {list}"
    );
    // Disconnecting the socket takes the windows away, as for socket windows.
    let _ = server.disconnect(client);
    assert_eq!(server.server().window_list().1, 0);
}

#[test]
fn a_mach_window_and_a_socket_window_stack_and_list_together() {
    use sugarplum_mig::window::{CreateWindow, SetWindowLevel};
    use sugarplum_models::{OrderPlace, WindowLevel};
    let mut server = server();
    let mach = connect(&mut server, 500, "com.apple.calculator");
    // The socket client.
    let socket = server.connect().unwrap();
    let hello = |server: &mut MachWindowServer<NoPixels>, message| {
        server.handle(
            socket,
            Header {
                pid: Pid(600),
                seq: Seq(1),
            },
            message,
            &[],
        )
    };
    let _ = hello(&mut server, ClientMessage::Connect);
    let fx = hello(
        &mut server,
        ClientMessage::Create {
            wid: WindowId::NONE,
            rect: DesktopRect::new(200, 100, 300, 200),
            backing_type: BackingType::Buffered,
        },
    );
    assert!(!fx.deliveries.is_empty());
    // The Mach client creates a window and shapes it.
    let create = CreateWindow {
        backing: BackingType::Buffered,
        shape: window_region(0, 0).cast_unit(),
        flags: 0,
        tags: WindowTags::default(),
        extra: 0,
    };
    let created = reply(&send(
        &mut server,
        mach,
        500,
        2,
        PortKind::Connection,
        &RequestMessage::encode(&create),
    ));
    let wid = WindowId(u32::from_le_bytes(
        Message::parse(&created).unwrap().body[8..12]
            .try_into()
            .unwrap(),
    ));
    let shape = sugarplum_mig::window::ShapeWindow {
        wid,
        shape: window_region(232, 321),
        mode: 1,
        flag: false,
    };
    assert_eq!(
        retcode(&reply(&send(
            &mut server,
            mach,
            500,
            3,
            PortKind::Connection,
            &RequestMessage::encode(&shape)
        ))),
        0
    );
    let moved = sugarplum_mig::window::MoveWindowOnMatchingDisplayChangedSeed {
        wid,
        point: DesktopPoint::new(50, 60),
        seed: sugarplum_models::DisplayChangedSeed(4),
    };
    let _ = send(
        &mut server,
        mach,
        500,
        0,
        PortKind::Connection,
        &RequestMessage::encode(&moved),
    );
    let level = SetWindowLevel {
        wid,
        level: WindowLevel::Floating,
    };
    assert_eq!(
        retcode(&reply(&send(
            &mut server,
            mach,
            500,
            4,
            PortKind::Connection,
            &RequestMessage::encode(&level)
        ))),
        0
    );
    let _ = server.handle(
        mach,
        Header {
            pid: Pid(500),
            seq: Seq::default(),
        },
        ClientMessage::Order {
            wid,
            place: OrderPlace::Above,
            relative_to: WindowId::NONE,
        },
        &[],
    );
    let (list, count) = server.server().window_list();
    assert_eq!(count, 2);
    let windows = list["windows"].as_array().unwrap();
    let ids: Vec<_> = windows
        .iter()
        .map(|w| w["owner_pid"].as_u64().unwrap())
        .collect();
    assert!(ids.contains(&500) && ids.contains(&600), "{ids:?}");
    let mine = windows.iter().find(|w| w["owner_pid"] == 500).unwrap();
    assert_eq!(
        (
            mine["bounds"]["x"].as_i64(),
            mine["bounds"]["w"].as_i64(),
            mine["level"].as_i64()
        ),
        (Some(50), Some(232), Some(3))
    );
}

/// A Mach client with one window, for the tests below.
fn client_with_window(
    server: &mut MachWindowServer<NoPixels>,
    pid: u32,
) -> (ConnectionId, WindowId) {
    use sugarplum_mig::window::CreateWindow;
    let client = connect(server, pid, "com.apple.calculator");
    let create = CreateWindow {
        backing: BackingType::Buffered,
        shape: window_region(0, 0).cast_unit(),
        flags: 0,
        tags: WindowTags::default(),
        extra: 0,
    };
    let created = reply(&send(
        server,
        client,
        pid,
        2,
        PortKind::Connection,
        &RequestMessage::encode(&create),
    ));
    let wid = WindowId(u32::from_le_bytes(
        Message::parse(&created).unwrap().body[8..12]
            .try_into()
            .unwrap(),
    ));
    (client, wid)
}

fn word(reply: &[u8], at: usize) -> u32 {
    let body = Message::parse(reply).unwrap().body;
    u32::from_le_bytes(body[at..at + 4].try_into().unwrap())
}

#[test]
fn what_is_set_on_a_window_is_what_the_getters_return() {
    use sugarplum_mig::window::*;
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 700);
    let mut token = 10;
    let mut call = |server: &mut MachWindowServer<NoPixels>, request: Vec<u8>| {
        token += 1;
        reply(&send(
            server,
            client,
            700,
            token,
            PortKind::Connection,
            &request,
        ))
    };
    // Tags: set two bits, clear one.
    let set = SetWindowListTags {
        windows: vec![wid],
        tags: WindowTags::from_low_u64(0x1_0000_0003),
        clear: false,
    };
    assert_eq!(retcode(&call(&mut server, set.encode())), 0);
    let clear = SetWindowListTags {
        windows: vec![wid],
        tags: WindowTags::from_low_u64(0x1),
        clear: true,
    };
    assert_eq!(retcode(&call(&mut server, clear.encode())), 0);
    let tags = call(&mut server, GetWindowTags { wid }.encode());
    assert_eq!((word(&tags, 12), word(&tags, 16)), (0x2, 0x1));
    // Level, resolution, alpha, color profile, event mask, one-shot.
    assert_eq!(
        retcode(&call(
            &mut server,
            SetWindowLevel {
                wid,
                level: sugarplum_models::WindowLevel::Floating
            }
            .encode()
        )),
        0
    );
    assert_eq!(
        word(&call(&mut server, GetWindowLevel { wid }.encode()), 12),
        3
    );
    assert_eq!(
        retcode(&call(
            &mut server,
            SetWindowResolution {
                wid,
                resolution: PixelScale::new(2.0)
            }
            .encode()
        )),
        0
    );
    assert_eq!(
        f32::from_bits(word(
            &call(&mut server, GetWindowResolution { wid }.encode()),
            12
        )),
        2.0
    );
    assert_eq!(
        retcode(&call(
            &mut server,
            SetWindowHasAlpha {
                wid,
                has_alpha: false
            }
            .encode()
        )),
        0
    );
    assert_eq!(
        word(&call(&mut server, GetWindowHasAlpha { wid }.encode()), 12) & 0xff,
        0
    );
    assert_eq!(
        retcode(&call(
            &mut server,
            SetWindowColorProfile {
                wid,
                color_space: ColorSpaceId(0x1234)
            }
            .encode()
        )),
        0
    );
    assert_eq!(
        word(
            &call(&mut server, GetWindowColorProfile { wid }.encode()),
            12
        ),
        0x1234
    );
    assert_eq!(
        retcode(&call(
            &mut server,
            SetWindowEventMask {
                wid,
                mask: EventMask::from_bits_retain(0xee5c_ffde)
            }
            .encode()
        )),
        0
    );
    assert_eq!(
        retcode(&call(
            &mut server,
            SetWindowIsOneShot {
                wid,
                one_shot: true
            }
            .encode()
        )),
        0
    );
    let mach = server.mach_window((Pid(700), wid)).unwrap().clone();
    assert_eq!(
        (mach.event_mask.bits(), mach.one_shot, mach.color_space),
        (0xee5c_ffde, true, ColorSpaceId(0x1234))
    );
    // A title through the property route lands where the socket protocol's title does, and is listed.
    let title = SetWindowProperty {
        wid,
        key: "kCGSWindowTitle".into(),
        value: PropertyValue::String("Calculator".into()),
    };
    assert_eq!(retcode(&call(&mut server, title.encode())), 0);
    assert_eq!(
        server.server().window_list().0["windows"][0]["title"],
        "Calculator"
    );
    assert!(
        server
            .mach_window((Pid(700), wid))
            .unwrap()
            .properties
            .contains_key("kCGSWindowTitle")
    );
    let fade = SetWindowProperty {
        wid,
        key: "FadeOnOrderOut".into(),
        value: PropertyValue::Bool(true),
    };
    assert_eq!(retcode(&call(&mut server, fade.encode())), 0);
    let delete = DeleteWindowProperty {
        wid,
        key: "kCGSWindowTitle".into(),
    };
    assert_eq!(retcode(&call(&mut server, delete.encode())), 0);
    assert!(
        !server
            .mach_window((Pid(700), wid))
            .unwrap()
            .properties
            .contains_key("kCGSWindowTitle")
    );
    // The size comes from the shape, in window coordinates.
    let shape = ShapeWindow {
        wid,
        shape: window_region(232, 321),
        mode: 1,
        flag: false,
    };
    assert_eq!(retcode(&call(&mut server, shape.encode())), 0);
    let bounds = call(&mut server, GetWindowShapeBounds { wid }.encode());
    assert_eq!(
        [12, 16, 20, 24].map(|at| word(&bounds, at)),
        [0, 0, 232, 321]
    );
}

#[test]
fn a_connection_cannot_touch_another_connections_window() {
    use sugarplum_mig::window::SetWindowLevel;
    let mut server = server();
    let (_, wid) = client_with_window(&mut server, 800);
    let other = connect(&mut server, 801, "com.apple.textedit");
    let level = SetWindowLevel {
        wid,
        level: sugarplum_models::WindowLevel::Floating,
    };
    let answered = reply(&send(
        &mut server,
        other,
        801,
        5,
        PortKind::Connection,
        &RequestMessage::encode(&level),
    ));
    assert_ne!(retcode(&answered), 0);
    assert_eq!(
        i32::from(server.server().window((Pid(800), wid)).unwrap().level()),
        0
    );
}

#[test]
fn the_display_state_is_sent_to_a_client_that_has_none_and_withheld_from_one_that_has_it() {
    use sugarplum_mig::session::GetDisplaySystemState;
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 900);
    let ask = |server: &mut MachWindowServer<NoPixels>, seed: u32, token: u32| {
        let request = RequestMessage::encode(&GetDisplaySystemState {
            first: sugarplum_mig::session::Word(seed),
            second: sugarplum_mig::session::Word(0),
        });
        reply(&send(
            server,
            client,
            900,
            token,
            PortKind::Session,
            &request,
        ))
    };
    let state = ask(&mut server, 0, 20);
    let message = Message::parse(&state).unwrap();
    assert_eq!(message.region(0).map(<[u8]>::len), Some(2534));
    assert_eq!(&message.region(0).unwrap()[4..12], &8u64.to_le_bytes());
    let unchanged = ask(&mut server, 8, 21);
    assert_eq!(
        Message::parse(&unchanged)
            .unwrap()
            .region(0)
            .map(<[u8]>::len),
        Some(0)
    );
}

/// A socket that presents for `pid`, and what the server did with its hello.
fn presenter(server: &mut MachWindowServer<NoPixels>, pid: u32) -> ConnectionId {
    let socket = server.connect().unwrap();
    let _ = server.handle(
        socket,
        Header {
            pid: Pid(pid),
            seq: Seq::default(),
        },
        ClientMessage::Present,
        &[],
    );
    socket
}

fn flush<B: Backings>(
    server: &mut MachWindowServer<B>,
    from: ConnectionId,
    pid: u32,
    wid: WindowId,
    width: u32,
    height: u32,
) {
    let message = ClientMessage::Flush {
        wid,
        size: sugarplum_models::PixelSize::new(width, height),
        stride: Stride(width * 4),
        generation: 1,
        frame: 1,
    };
    let _ = server.handle(
        from,
        Header {
            pid: Pid(pid),
            seq: Seq::default(),
        },
        message,
        &[],
    );
}

#[test]
fn a_presenter_publishes_frames_of_its_own_process_windows_and_no_others() {
    use sugarplum_mig::window::ShapeWindow;
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1000);
    let (other_client, other) = client_with_window(&mut server, 1001);
    // Shape both windows over Mach, as Calculator does after creating them at 0x0.
    for (who, pid, wid) in [(client, 1000, wid), (other_client, 1001, other)] {
        let shape = ShapeWindow {
            wid,
            shape: window_region(232, 321),
            mode: 1,
            flag: false,
        };
        assert_eq!(
            retcode(&reply(&send(
                &mut server,
                who,
                pid,
                9,
                PortKind::Connection,
                &RequestMessage::encode(&shape)
            ))),
            0
        );
    }
    let presenting = presenter(&mut server, 1000);
    assert!(server.is_presenter(presenting));
    // The presenter is not an app: no pid is bound to its socket, so the app's client is still the one for the pid.
    assert!(!server.is_presenter(client));
    flush(&mut server, presenting, 1000, wid, 232, 321);
    assert_eq!(
        server
            .server()
            .window((Pid(1000), wid))
            .unwrap()
            .backing_size(),
        sugarplum_models::PixelSize::new(232, 321)
    );
    // A frame for another process's window, even with that process's pid in the header, is refused: the presenter
    // presents for 1000 only.
    flush(&mut server, presenting, 1001, other, 232, 321);
    assert_eq!(
        server
            .server()
            .window((Pid(1001), other))
            .unwrap()
            .backing_size(),
        sugarplum_models::PixelSize::default()
    );
    // Nor can it name a window of its own pid that it does not have, or send anything but frames.
    flush(&mut server, presenting, 1000, WindowId(9999), 10, 10);
    let fx = server.handle(
        presenting,
        Header {
            pid: Pid(1000),
            seq: Seq::default(),
        },
        ClientMessage::Release { wid },
        &[],
    );
    assert!(fx.deliveries.is_empty());
    assert!(
        server.server().window((Pid(1000), wid)).is_some(),
        "a presenter cannot release windows"
    );
    // A process with no connection cannot present, and an app's own socket cannot become a presenter.
    let stranger = presenter(&mut server, 4242);
    assert!(!server.is_presenter(stranger));
    let app_socket = |server: &mut MachWindowServer<NoPixels>| {
        let _ = server.handle(
            client,
            Header {
                pid: Pid(1000),
                seq: Seq::default(),
            },
            ClientMessage::Present,
            &[],
        );
        server.is_presenter(client)
    };
    assert!(!app_socket(&mut server));
    // When the app's connection goes, its windows go with it, presenter or not.
    let _ = server.disconnect(client);
    assert!(server.server().window((Pid(1000), wid)).is_none());
    // And the presenter's own disconnect leaves other windows alone.
    let _ = server.disconnect(presenting);
    assert!(server.server().window((Pid(1001), other)).is_some());
}

#[test]
fn a_shape_after_a_move_keeps_the_windows_origin() {
    use sugarplum_mig::window::{
        GetWindowShapeBounds, MoveWindowOnMatchingDisplayChangedSeed, ShapeWindow,
    };
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1100);
    let mut token = 10;
    let mut call = |server: &mut MachWindowServer<NoPixels>, request: Vec<u8>| {
        token += 1;
        reply(&send(
            server,
            client,
            1100,
            token,
            PortKind::Connection,
            &request,
        ))
    };
    let shape = |width, height| ShapeWindow {
        wid,
        shape: window_region(width, height),
        mode: 5,
        flag: true,
    };
    assert_eq!(retcode(&call(&mut server, shape(326, 215).encode())), 0);
    let moved = MoveWindowOnMatchingDisplayChangedSeed {
        wid,
        point: DesktopPoint::new(840, 60),
        seed: sugarplum_models::DisplayChangedSeed(4),
    };
    assert_eq!(retcode(&call(&mut server, moved.encode())), 0);
    let bounds = call(&mut server, GetWindowShapeBounds { wid }.encode());
    assert_eq!(
        [12, 16, 20, 24].map(|at| word(&bounds, at)),
        [840, 60, 326, 215]
    );
    // The later shape changes the size and not the position.
    assert_eq!(retcode(&call(&mut server, shape(232, 321).encode())), 0);
    let bounds = call(&mut server, GetWindowShapeBounds { wid }.encode());
    assert_eq!(
        [12, 16, 20, 24].map(|at| word(&bounds, at)),
        [840, 60, 232, 321]
    );
    // A move for a seed that is not current does nothing.
    let stale = MoveWindowOnMatchingDisplayChangedSeed {
        wid,
        point: DesktopPoint::new(1, 2),
        seed: sugarplum_models::DisplayChangedSeed(99),
    };
    assert_eq!(retcode(&call(&mut server, stale.encode())), 0);
    let bounds = call(&mut server, GetWindowShapeBounds { wid }.encode());
    assert_eq!(
        [12, 16, 20, 24].map(|at| word(&bounds, at)),
        [840, 60, 232, 321]
    );
    // A shape whose corner does not fit in desktop points at the window's origin is refused and changes nothing.
    let far = MoveWindowOnMatchingDisplayChangedSeed {
        wid,
        point: DesktopPoint::new(i32::MAX - 10, 0),
        seed: sugarplum_models::DisplayChangedSeed(4),
    };
    assert_eq!(retcode(&call(&mut server, far.encode())), 0);
    let refused = call(&mut server, shape(232, 321).encode());
    assert_eq!(retcode(&refused), -304);
    let bounds = call(&mut server, GetWindowShapeBounds { wid }.encode());
    assert_eq!(
        [12, 16, 20, 24].map(|at| word(&bounds, at)),
        [(i32::MAX - 10) as u32, 0, 232, 321]
    );
}

// ------------------------------------------------------------------------------------- the real backing interface

/// Backings that behave as the compositor's do: `map` opens the window's file (`paths::backing`) and keeps its bytes, and
/// `pixels` hands them out only if the file exists. The test creates the file the way the readback library writes one.
#[derive(Clone, Default)]
struct Files(std::rc::Rc<std::cell::RefCell<FilesState>>);

#[derive(Default)]
struct FilesState {
    /// The files that exist, by window key.
    files: FxHashMap<WindowKey, Vec<u8>>,
    mapped: FxHashMap<WindowKey, Vec<u8>>,
    /// The path each `map` call opened.
    opened: Vec<(WindowKey, String)>,
}

impl Backings for Files {
    fn map(&mut self, key: WindowKey) {
        let mut state = self.0.borrow_mut();
        let path = sugarplum_models::paths::backing(key.0, key.1).into_path_buf();
        state.opened.push((key, path.display().to_string()));
        if let Some(bytes) = state.files.get(&key).cloned() {
            state.mapped.insert(key, bytes);
        }
    }

    fn unmap(&mut self, key: WindowKey) {
        self.0.borrow_mut().mapped.remove(&key);
    }

    fn store(&mut self, _: WindowKey, _: sugarplum_models::PixelSize, _: u32, _: &[u8]) {}

    fn pixels(&self, key: WindowKey) -> Option<&[u8]> {
        // The borrow cannot outlive this call, so the bytes are leaked for the test: a window's frame is small.
        self.0
            .borrow()
            .mapped
            .get(&key)
            .map(|bytes| &*Box::leak(bytes.clone().into_boxed_slice()))
    }
}

/// What the compositor's `Scene::import_dirty` does for every dirty window: take the pixels the backing holds, check they
/// cover the frame (`Window::bitmap`), and mark the window presented. Nothing is marked by hand.
fn import_dirty(server: &mut MachWindowServer<Files>) -> Vec<WindowKey> {
    let dirty: Vec<WindowKey> = server
        .server()
        .dirty_windows()
        .map(sugarplum_windowserver_base::Window::key)
        .collect();
    let mut imported = Vec::new();
    for key in dirty {
        let (Some(win), Some(pixels)) = (
            server.server().window(key),
            server.server().backings().pixels(key),
        ) else {
            continue;
        };
        if win.bitmap(pixels).is_none() {
            continue;
        }
        server.mark_presented(key);
        imported.push(key);
    }
    imported
}

fn presenter_deliveries(fx: &Effects, presenter: ConnectionId) -> Vec<&ServerMessage> {
    fx.deliveries
        .iter()
        .filter(|delivery| delivery.to == presenter)
        .map(|delivery| &delivery.message)
        .collect()
}

#[test]
fn a_frame_reaches_the_screen_only_at_the_backing_size_the_server_expects() {
    use sugarplum_mig::window::{
        MoveWindowOnMatchingDisplayChangedSeed, OrderFrontConditionally, ShapeWindow,
    };
    // A display whose scale is 2, as the Debian VM's compositor had: a window's backing is twice its size even though the
    // app's layer says 1.
    let files = Files::default();
    let config = Config {
        desktop: DesktopSize::new(1280, 800),
        scale: sugarplum_models::DisplayScale::new(2),
        keyboard_layout: "us".to_string(),
        hotkeys: false,
    };
    let mut server = MachWindowServer::new(config, SessionUser::default(), files.clone());
    let pid = 87;
    let call = |server: &mut MachWindowServer<Files>, client, token, port, payload: &[u8]| {
        let id = Message::parse(payload).unwrap().header.id;
        let message = ClientMessage::MachRequest {
            port,
            msgh_id: id,
            len: payload.len() as u32,
        };
        server.handle(
            client,
            Header {
                pid: Pid(pid),
                seq: Seq(token),
            },
            message,
            payload,
        )
    };
    let client = server.connect().unwrap();
    let hello = NewConnectionPort {
        event_port: PortHandle(3),
        bundle: "com.apple.calculator".into(),
        flags: ClientFlags([0, 0, 1]),
    };
    let _ = call(
        &mut server,
        client,
        1,
        PortKind::Session,
        &RequestMessage::encode(&hello),
    );
    let create = sugarplum_mig::window::CreateWindow {
        backing: BackingType::Buffered,
        shape: window_region(0, 0).cast_unit(),
        flags: 0,
        tags: WindowTags::default(),
        extra: 0,
    };
    let created = reply(&call(
        &mut server,
        client,
        2,
        PortKind::Connection,
        &RequestMessage::encode(&create),
    ));
    let wid = WindowId(u32::from_le_bytes(
        Message::parse(&created).unwrap().body[8..12]
            .try_into()
            .unwrap(),
    ));
    let shape = ShapeWindow {
        wid,
        shape: window_region(232, 321),
        mode: 5,
        flag: true,
    };
    let _ = call(
        &mut server,
        client,
        3,
        PortKind::Connection,
        &RequestMessage::encode(&shape),
    );
    let moved = MoveWindowOnMatchingDisplayChangedSeed {
        wid,
        point: DesktopPoint::new(840, 60),
        seed: sugarplum_models::DisplayChangedSeed(4),
    };
    let _ = call(
        &mut server,
        client,
        0,
        PortKind::Connection,
        &RequestMessage::encode(&moved),
    );
    let _ = call(
        &mut server,
        client,
        4,
        PortKind::Connection,
        &RequestMessage::encode(&shape),
    );
    let order = OrderFrontConditionally {
        psn: sugarplum_models::ProcessSerialNumber { high: 0, low: 1 },
        wid,
        event_time: HostTime::default(),
    };
    let _ = call(
        &mut server,
        client,
        5,
        PortKind::Connection,
        &RequestMessage::encode(&order),
    );
    let key = (Pid(pid), wid);
    let rect = server.server().window(key).unwrap().rect();
    assert_eq!(
        (
            rect.origin.x,
            rect.origin.y,
            rect.size.width,
            rect.size.height
        ),
        (840, 60, 232, 321)
    );

    // The presenter's hello is answered with the session's display, and that is the only thing it is sent.
    let presenting = server.connect().unwrap();
    let fx = server.handle(
        presenting,
        Header {
            pid: Pid(pid),
            seq: Seq(1),
        },
        ClientMessage::Present,
        &[],
    );
    let sent = presenter_deliveries(&fx, presenting);
    let [ServerMessage::Reply(answer)] = sent[..] else {
        panic!("expected one reply, got {sent:?}")
    };
    let connected = answer
        .body::<sugarplum_protocol::Connected>()
        .expect("the display");
    assert_eq!(connected.display.scale_factor(), 2);
    // The size the library chooses from that reply is the size the server will take.
    let wanted = sugarplum_models::display::backing_size(
        DesktopSize::new(232, 321),
        connected.display.window_scale(PixelScale::new(1.0)),
    );
    assert_eq!(wanted, sugarplum_models::PixelSize::new(464, 642));

    let stage = |width: u32, height: u32| {
        files
            .0
            .borrow_mut()
            .files
            .insert(key, vec![0xff; (width * height * 4) as usize]);
    };
    // A frame at the layer's own size is not the backing of a window on this display: refused, nothing is mapped, the
    // presenter is sent nothing, and the window stays off screen.
    stage(232, 321);
    let flush = |server: &mut MachWindowServer<Files>, width, height| {
        let message = ClientMessage::Flush {
            wid,
            size: sugarplum_models::PixelSize::new(width, height),
            stride: Stride(width * 4),
            generation: 1,
            frame: 1,
        };
        server.handle(
            presenting,
            Header {
                pid: Pid(pid),
                seq: Seq::default(),
            },
            message,
            &[],
        )
    };
    let fx = flush(&mut server, 232, 321);
    assert!(
        presenter_deliveries(&fx, presenting).is_empty(),
        "a refused frame is not acknowledged"
    );
    assert!(files.0.borrow().opened.is_empty());
    assert!(import_dirty(&mut server).is_empty());
    assert_eq!(
        server.server().window_list().0["windows"][0]["onscreen"],
        false
    );
    // At the backing size it is accepted and acknowledged: the server opens the window's file, and the import puts it on screen.
    stage(464, 642);
    let fx = flush(&mut server, 464, 642);
    let sent = presenter_deliveries(&fx, presenting);
    assert!(
        matches!(sent[..], [&ServerMessage::FrameAccepted { wid: accepted, generation: 1, frame: 1 }] if accepted == wid),
        "{sent:?}"
    );
    let expected_path = sugarplum_models::paths::backing(Pid(pid), wid)
        .into_path_buf()
        .display()
        .to_string();
    assert!(
        expected_path.ends_with(&format!("{pid}-{}.shm", wid.0)),
        "{expected_path}"
    );
    assert_eq!(files.0.borrow().opened, [(key, expected_path)]);
    assert_eq!(import_dirty(&mut server), [key]);
    let (list, _) = server.server().window_list();
    let main = &list["windows"][0];
    assert_eq!(
        (main["onscreen"].as_bool(), main["ordered_in"].as_bool()),
        (Some(true), Some(true))
    );
    assert_eq!(
        (main["bounds"]["x"].as_i64(), main["bounds"]["y"].as_i64()),
        (Some(840), Some(60))
    );
}

#[test]
fn the_spaces_are_answered_from_the_spaces_model() {
    use sugarplum_mig::connection::{CopySpaces, CopySpacesForWindows};
    use sugarplum_models::SpaceId;
    use sugarplum_protocol::spaces;
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1200);
    let ids = |answer: &[u8]| -> Vec<u64> {
        let message = Message::parse(answer).unwrap();
        // The reply is an out-of-line array of u64 ids and then the NDR record and the number of ids.
        let bytes = message.region(0).unwrap();
        assert_eq!(
            u32::from_le_bytes(message.body[8..12].try_into().unwrap()) as usize,
            bytes.len() / 8
        );
        bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|id| u64::from_le_bytes(*id))
            .collect()
    };
    let spaces = reply(&send(
        &mut server,
        client,
        1200,
        30,
        PortKind::Connection,
        &RequestMessage::encode(&CopySpaces {
            mask: SpaceMask(0x0008_0007),
        }),
    ));
    assert_eq!(ids(&spaces), [1]);
    // A window that was never added to a Space is in the current one.
    let request = CopySpacesForWindows {
        mask: SpaceMask(0x0001_0007),
        windows: vec![wid],
    };
    let for_windows = reply(&send(
        &mut server,
        client,
        1200,
        31,
        PortKind::Connection,
        &RequestMessage::encode(&request),
    ));
    assert_eq!(ids(&for_windows), [1]);
    // A second Space that holds the window too: two ids.
    let mut change = |request: spaces::Request| -> Vec<u8> {
        let payload = spaces::encode(&request).unwrap();
        let header = Header {
            pid: Pid(1200),
            seq: Seq(33),
        };
        let len = payload.len() as u32;
        let mut fx = server.handle(client, header, ClientMessage::Spaces { len }, &payload);
        fx.deliveries.pop().expect("a reply").payload
    };
    let second: SpaceId =
        spaces::decode(&change(spaces::Request::Create(SpaceType::User))).unwrap();
    change(spaces::Request::AddWindows {
        windows: vec![wid],
        spaces: vec![SpaceId::USER, second],
    });
    for payload in [
        RequestMessage::encode(&CopySpaces {
            mask: SpaceMask(0x0008_0007),
        }),
        RequestMessage::encode(&request),
    ] {
        let two = reply(&send(
            &mut server,
            client,
            1200,
            34,
            PortKind::Connection,
            &payload,
        ));
        assert_eq!(ids(&two), [SpaceId::USER.0, second.0]);
    }
    // A count that disagrees with the array is refused.
    let mut bad = RequestMessage::encode(&request);
    let at = bad.len() - 4 - 4;
    let count_at =
        Message::parse(&bad).unwrap().body.as_ptr() as usize - bad.as_ptr() as usize + 12;
    assert_ne!(at, 0);
    bad[count_at..count_at + 4].copy_from_slice(&2u32.to_le_bytes());
    let refused = reply(&send(
        &mut server,
        client,
        1200,
        32,
        PortKind::Connection,
        &bad,
    ));
    // MIG_TYPE_ERROR, as in the stub.
    assert_eq!(retcode(&refused), -300);
}

#[test]
fn the_session_dictionary_is_built_from_the_servers_user_and_the_requests_ids() {
    use sugarplum_mig::connection::CopySessionClientDictionary;
    use sugarplum_mig::plist::{Plist, Value};
    let server = |long_name: &str| {
        let config = Config {
            desktop: DesktopSize::new(1280, 800),
            scale: sugarplum_models::DisplayScale::new(1),
            keyboard_layout: "us".to_string(),
            hotkeys: false,
        };
        let user = SessionUser {
            gid: 20,
            short_name: "tester".into(),
            long_name: long_name.into(),
        };
        MachWindowServer::new(config, user, NoPixels::default())
    };
    let ask = |server: &mut MachWindowServer<NoPixels>| {
        let socket = server.connect().unwrap();
        let request = CopySessionClientDictionary {
            audit_session: 100_006,
            uid: 501,
            zero: 0,
        };
        let answer = reply(&send(
            server,
            socket,
            1300,
            1,
            PortKind::Session,
            &RequestMessage::encode(&request),
        ));
        let message = Message::parse(&answer).unwrap();
        let plist = message.region(0).unwrap();
        assert_eq!(
            u32::from_le_bytes(message.body[8..12].try_into().unwrap()) as usize,
            plist.len()
        );
        let plist = Plist::from(plist.to_vec());
        plist.read().unwrap().into_dictionary().unwrap()
    };
    let entries = ask(&mut server("Test User"));
    let int = |number: i64| Value::from(number);
    let text = |text: &str| Value::String(text.into());
    let expected = [
        ("kCGSSessionOnConsoleKey", Value::Boolean(true)),
        ("kCGSSessionIDKey", int(257)),
        ("kSCSecuritySessionID", int(100_006)),
        ("kCGSSessionAuditIDKey", int(100_006)),
        ("kCGSSessionUserIDKey", int(501)),
        ("kCGSSessionGroupIDKey", int(20)),
        ("kCGSSessionUserNameKey", text("tester")),
        ("kCGSessionLongUserNameKey", text("Test User")),
        ("kCGSessionLoginDoneKey", Value::Boolean(true)),
        ("kCGSSessionSystemSafeBoot", Value::Boolean(false)),
        ("kCGSSessionLoginwindowSafeLogin", Value::Boolean(false)),
    ];
    assert_eq!(entries.len(), expected.len());
    for ((key, value), (expected_key, expected_value)) in entries.iter().zip(expected) {
        assert_eq!((key.as_str(), value), (expected_key, &expected_value));
    }
    // With no full name the long name is the short one.
    let entries = ask(&mut server(""));
    assert_eq!(
        entries.iter().nth(7),
        Some((&"kCGSessionLongUserNameKey".to_owned(), &text("tester")))
    );
}

/// A region of a window of `width` by `height` points, in the window's own coordinates.
fn window_region(
    width: i32,
    height: i32,
) -> sugarplum_mig::region::Region<sugarplum_models::WindowLocal> {
    sugarplum_mig::region::Region::from_box(sugarplum_models::WindowBox::new(
        euclid::point2(0, 0),
        euclid::point2(width, height),
    ))
}

#[test]
fn window_zero_and_unknown_windows_are_answered_1000_and_change_nothing() {
    use sugarplum_mig::window::{
        GetWindowLevel, GetWindowOwner, SetWindowLevel, SetWindowListTags,
    };
    // Before batch 1 a setter naming window 0 skipped the ownership check (`!getter && window != NONE && !owns_window`) and
    // was applied, a setter naming a window nobody made was refused with MIG_BAD_ARGUMENTS (-304), and a getter on one was
    // answered with a status of 0; each of the assertions below fails on that code.
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 810);
    let unknown = WindowId(wid.0 + 50);
    let mut token = 10;
    let mut ask = |server: &mut MachWindowServer<NoPixels>, request: Vec<u8>| {
        token += 1;
        reply(&send(
            server,
            client,
            810,
            token,
            PortKind::Connection,
            &request,
        ))
    };
    for named in [WindowId::NONE, unknown] {
        let set = SetWindowLevel {
            wid: named,
            level: sugarplum_models::WindowLevel::Floating,
        };
        let answer = ask(&mut server, RequestMessage::encode(&set));
        assert_eq!(
            (answer.len(), retcode(&answer)),
            (36, 1000),
            "SetWindowLevel on {named:?}"
        );
        let get = ask(
            &mut server,
            RequestMessage::encode(&GetWindowLevel { wid: named }),
        );
        assert_eq!(
            (get.len(), retcode(&get)),
            (36, 1000),
            "GetWindowLevel on {named:?}"
        );
        let owner = ask(
            &mut server,
            RequestMessage::encode(&GetWindowOwner { wid: named }),
        );
        assert_eq!(
            (owner.len(), retcode(&owner)),
            (36, 1000),
            "GetWindowOwner on {named:?}"
        );
        let shape = sugarplum_mig::window::ShapeWindow {
            wid: named,
            shape: window_region(50, 40),
            mode: 1,
            flag: false,
        };
        let answer = ask(&mut server, RequestMessage::encode(&shape));
        assert_eq!(retcode(&answer), 1000, "ShapeWindow on {named:?}");
        let tags = SetWindowListTags {
            windows: vec![named],
            tags: WindowTags::from_low_u64(1),
            clear: false,
        };
        let answer = ask(&mut server, RequestMessage::encode(&tags));
        assert_eq!(retcode(&answer), 1000, "SetWindowListTags on {named:?}");
    }
    // Nothing was created or changed: still the one window, at level 0 and without the tag.
    assert_eq!(server.server().window_list().1, 1);
    let window = server.server().window((Pid(810), wid)).unwrap();
    assert_eq!(i32::from(window.level()), 0);
    assert!(server.server().window((Pid(810), WindowId::NONE)).is_none());
    assert!(server.server().window((Pid(810), unknown)).is_none());
}

#[test]
fn a_list_of_tags_applies_to_each_owned_window_and_fails_if_it_owns_none() {
    use sugarplum_mig::window::{GetWindowTags, SetWindowListTags};
    let mut server = server();
    let (client, first) = client_with_window(&mut server, 820);
    let create = sugarplum_mig::window::CreateWindow {
        backing: BackingType::Buffered,
        shape: window_region(0, 0).cast_unit(),
        flags: 0,
        tags: WindowTags::default(),
        extra: 0,
    };
    let created = reply(&send(
        &mut server,
        client,
        820,
        3,
        PortKind::Connection,
        &RequestMessage::encode(&create),
    ));
    let second = WindowId(u32::from_le_bytes(
        Message::parse(&created).unwrap().body[8..12]
            .try_into()
            .unwrap(),
    ));
    let other = connect(&mut server, 821, "com.apple.textedit");
    let list = SetWindowListTags {
        windows: vec![first, second],
        tags: WindowTags::from_low_u64(0x6),
        clear: false,
    };
    let answer = reply(&send(
        &mut server,
        client,
        820,
        4,
        PortKind::Connection,
        &RequestMessage::encode(&list),
    ));
    assert_eq!(retcode(&answer), 0);
    for wid in [first, second] {
        let tags = reply(&send(
            &mut server,
            client,
            820,
            5,
            PortKind::Connection,
            &RequestMessage::encode(&GetWindowTags { wid }),
        ));
        assert_eq!(word(&tags, 12) & 0x6, 0x6, "window {wid:?}");
    }
    // Another connection owns none of them.
    let answer = reply(&send(
        &mut server,
        other,
        821,
        2,
        PortKind::Connection,
        &RequestMessage::encode(&list),
    ));
    assert_eq!(retcode(&answer), 1000);
}

#[test]
fn an_empty_list_of_tags_succeeds_and_changes_nothing() {
    use sugarplum_mig::window::{GetWindowTags, SetWindowListTags};
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 822);
    let mut ask = |request: Vec<u8>| {
        reply(&send(
            &mut server,
            client,
            822,
            3,
            PortKind::Connection,
            &request,
        ))
    };
    let before = ask(RequestMessage::encode(&GetWindowTags { wid }));
    let answer = ask(RequestMessage::encode(&SetWindowListTags {
        windows: vec![],
        tags: WindowTags::from_low_u64(0x6),
        clear: false,
    }));
    assert_eq!((answer.len(), retcode(&answer)), (36, 0));
    assert_eq!(ask(RequestMessage::encode(&GetWindowTags { wid })), before);
}

#[test]
fn the_stubs_errors_reach_the_client_as_the_replies_the_stub_sends() {
    use sugarplum_mig::window::CreateWindow;
    let mut server = server();
    let client = connect(&mut server, 830, "com.apple.calculator");
    let mut token = 1;
    let mut ask = |server: &mut MachWindowServer<NoPixels>, request: Vec<u8>| {
        token += 1;
        reply(&send(
            server,
            client,
            830,
            token,
            PortKind::Connection,
            &request,
        ))
    };
    let make = |backing: i32, shape| CreateWindow {
        backing: BackingType::from(backing),
        shape,
        flags: 0,
        tags: WindowTags::default(),
        extra: 0,
    };
    let valid = RequestMessage::encode(&make(5, window_region(1, 1).cast_unit()));
    // A zero-size region: a 36-byte status reply of 1000. A backing the stub does not take: 1001.
    let answer = ask(
        &mut server,
        RequestMessage::encode(&make(5, sugarplum_mig::region::Region::default())),
    );
    assert_eq!((answer.len(), retcode(&answer)), (36, 1000));
    let mut backing = valid.clone();
    let at = Message::parse(&valid).unwrap().body.as_ptr() as usize - valid.as_ptr() as usize + 8;
    backing[at..at + 4].copy_from_slice(&4u32.to_le_bytes());
    let answer = ask(&mut server, backing);
    assert_eq!((answer.len(), retcode(&answer)), (36, 1001));
    // A region whose size is not the body's count is MIG_TYPE_ERROR.
    let mut resized = valid.clone();
    resized[40..44].copy_from_slice(&8u32.to_le_bytes());
    let answer = ask(&mut server, resized);
    assert_eq!((answer.len(), retcode(&answer)), (36, -300));
    assert_eq!(
        server.server().window_list().1,
        0,
        "no refused request made a window"
    );
}

/// A Mach client of `pid` with a window shaped to `width` x `height`.
fn shaped_client(
    server: &mut MachWindowServer<NoPixels>,
    pid: u32,
    width: i32,
    height: i32,
) -> (ConnectionId, WindowId) {
    let (client, wid) = client_with_window(server, pid);
    let shape = sugarplum_mig::window::ShapeWindow {
        wid,
        shape: window_region(width, height),
        mode: 1,
        flag: false,
    };
    let answered = reply(&send(
        server,
        client,
        pid,
        9,
        PortKind::Connection,
        &RequestMessage::encode(&shape),
    ));
    assert_eq!(retcode(&answered), 0);
    (client, wid)
}

fn present(server: &mut MachWindowServer<NoPixels>, socket: ConnectionId, pid: u32) {
    let _ = server.handle(
        socket,
        Header {
            pid: Pid(pid),
            seq: Seq::default(),
        },
        ClientMessage::Present,
        &[],
    );
}

fn flush_with_stride(
    server: &mut MachWindowServer<NoPixels>,
    from: ConnectionId,
    pid: u32,
    wid: WindowId,
    (width, height): (u32, u32),
    stride: Stride,
) {
    let message = ClientMessage::Flush {
        wid,
        size: sugarplum_models::PixelSize::new(width, height),
        stride,
        generation: 1,
        frame: 1,
    };
    let _ = server.handle(
        from,
        Header {
            pid: Pid(pid),
            seq: Seq::default(),
        },
        message,
        &[],
    );
}

#[test]
fn a_presenter_never_flushes_a_window_of_a_socket_path_connection() {
    // A socket-path client of the same process owns a window. Before the Mach-connection test a flush of it passed the
    // owner check (`pid_of(owner) == presenting`) and was accepted, so the backing assertion below failed.
    let mut server = server();
    let _mach = connect(&mut server, 1200, "com.apple.calculator");
    let socket = server.connect().unwrap();
    let hello = |server: &mut MachWindowServer<NoPixels>, message| {
        server.handle(
            socket,
            Header {
                pid: Pid(1200),
                seq: Seq(1),
            },
            message,
            &[],
        )
    };
    let _ = hello(&mut server, ClientMessage::Connect);
    let _ = hello(
        &mut server,
        ClientMessage::Create {
            wid: WindowId::NONE,
            rect: DesktopRect::new(0, 0, 300, 200),
            backing_type: BackingType::Buffered,
        },
    );
    let (_, socket_window) = server.server().window_list().0["windows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| (0, WindowId(w["number"].as_u64().unwrap() as u32)))
        .next()
        .unwrap();
    let presenting = presenter(&mut server, 1200);
    assert!(server.is_presenter(presenting));
    flush(&mut server, presenting, 1200, socket_window, 300, 200);
    assert_eq!(
        server
            .server()
            .window((Pid(1200), socket_window))
            .unwrap()
            .backing_size(),
        sugarplum_models::PixelSize::default(),
        "a presenter's frame for a socket-path window is refused"
    );
}

#[test]
fn a_presenter_is_bound_once_and_there_is_one_per_process() {
    // Before: a second `Present` from a presenter re-bound it to the pid in the new header, and a second socket could
    // present for the same pid; both assertions on `is_presenter` and the other process's window failed.
    let mut server = server();
    let (_, first) = shaped_client(&mut server, 1300, 100, 100);
    let (_, second) = shaped_client(&mut server, 1301, 100, 100);
    let presenting = presenter(&mut server, 1300);
    assert!(server.is_presenter(presenting));
    // Re-presenting for another process changes nothing.
    present(&mut server, presenting, 1301);
    flush(&mut server, presenting, 1301, second, 100, 100);
    assert_eq!(
        server
            .server()
            .window((Pid(1301), second))
            .unwrap()
            .backing_size(),
        sugarplum_models::PixelSize::default()
    );
    flush(&mut server, presenting, 1300, first, 100, 100);
    assert_eq!(
        server
            .server()
            .window((Pid(1300), first))
            .unwrap()
            .backing_size(),
        sugarplum_models::PixelSize::new(100, 100)
    );
    // A second socket cannot present for the same process.
    let again = presenter(&mut server, 1300);
    assert!(!server.is_presenter(again));
}

#[test]
fn a_frame_for_a_window_that_is_not_ordered_in_is_stored_and_not_mapped() {
    use sugarplum_mig::window::OrderFrontConditionally;
    // Before: a Mach window had `ordered: None`, which a flush treats as "not ordered out", so the frame mapped it.
    let mut server = server();
    let (client, wid) = shaped_client(&mut server, 1400, 100, 100);
    let presenting = presenter(&mut server, 1400);
    flush(&mut server, presenting, 1400, wid, 100, 100);
    let window = server.server().window((Pid(1400), wid)).unwrap();
    assert_eq!(
        window.backing_size(),
        sugarplum_models::PixelSize::new(100, 100),
        "the frame is stored"
    );
    assert!(
        !window.is_mapped(),
        "a window the app has not ordered in is not mapped by a frame"
    );
    // Ordering it in maps it, with the stored frame.
    let order = OrderFrontConditionally {
        psn: sugarplum_models::ProcessSerialNumber { high: 0, low: 1 },
        wid,
        event_time: HostTime::default(),
    };
    let answered = reply(&send(
        &mut server,
        client,
        1400,
        20,
        PortKind::Connection,
        &RequestMessage::encode(&order),
    ));
    assert_eq!(retcode(&answered), 0);
    assert!(
        server
            .server()
            .window((Pid(1400), wid))
            .unwrap()
            .is_mapped()
    );
}

#[test]
fn a_frames_stride_may_not_exceed_its_row_rounded_up_to_the_alignment() {
    // Before: any stride at least the row's bytes was taken, so a huge one made the renderer read past the buffer.
    let mut server = server();
    let (_, wid) = shaped_client(&mut server, 1500, 100, 100);
    let presenting = presenter(&mut server, 1500);
    let max = sugarplum_models::display::max_stride(100);
    assert_eq!(
        max,
        Stride(448),
        "100 pixels are 400 bytes, rounded up to 64"
    );
    flush_with_stride(
        &mut server,
        presenting,
        1500,
        wid,
        (100, 100),
        Stride(max.0 + 4),
    );
    assert_eq!(
        server
            .server()
            .window((Pid(1500), wid))
            .unwrap()
            .backing_size(),
        sugarplum_models::PixelSize::default()
    );
    flush_with_stride(
        &mut server,
        presenting,
        1500,
        wid,
        (100, 100),
        Stride(u32::MAX),
    );
    assert_eq!(
        server.server().window((Pid(1500), wid)).unwrap().stride(),
        Stride(0)
    );
    flush_with_stride(&mut server, presenting, 1500, wid, (100, 100), max);
    assert_eq!(
        server.server().window((Pid(1500), wid)).unwrap().stride(),
        max
    );
}

#[test]
fn the_presenter_goes_with_the_processs_last_mach_connection() {
    // Before: the entry stayed after the process's connections were gone, so a later process with the same pid inherited it.
    let mut server = server();
    let (client, _) = shaped_client(&mut server, 1600, 100, 100);
    let second = connect(&mut server, 1600, "com.apple.calculator");
    let presenting = presenter(&mut server, 1600);
    assert!(server.is_presenter(presenting));
    let _ = server.disconnect(client);
    assert!(
        server.is_presenter(presenting),
        "one Mach connection is left"
    );
    let _ = server.disconnect(second);
    assert!(!server.is_presenter(presenting));
    // The same pid can present again for a new process that connects.
    let _ = connect(&mut server, 1600, "com.apple.calculator");
    let again = presenter(&mut server, 1600);
    assert!(server.is_presenter(again));
}

fn ask(
    server: &mut MachWindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
    token: u32,
    request: &[u8],
) -> Vec<u8> {
    reply(&send(
        server,
        client,
        pid,
        token,
        PortKind::Connection,
        request,
    ))
}

/// Send a request that has no reply port, as the relay forwards it (token 0): nothing comes back.
fn tell(server: &mut MachWindowServer<NoPixels>, client: ConnectionId, pid: u32, request: &[u8]) {
    let fx = send(server, client, pid, 0, PortKind::Connection, request);
    assert!(fx.deliveries.is_empty());
}

fn reserve(
    server: &mut MachWindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
    count: u32,
) -> Vec<u8> {
    use sugarplum_mig::connection::ReserveStructuralRegionIDRange;
    ask(
        server,
        client,
        pid,
        30,
        &RequestMessage::encode(&ReserveStructuralRegionIDRange { count, zero: 0 }),
    )
}

fn add_region(
    server: &mut MachWindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
    wid: WindowId,
    id: u64,
) {
    use sugarplum_mig::connection::{AddStructuralRegionOfType, UndecodedWords};
    let request = AddStructuralRegionOfType {
        kind: 1,
        wid,
        shape: window_region(10, 10),
        undecoded: UndecodedWords([0; 3]),
        after_count: 0,
        id: sugarplum_models::StructuralRegionId(id),
    };
    tell(server, client, pid, &RequestMessage::encode(&request));
}

#[test]
fn structural_regions_need_a_reserved_id_and_the_senders_window_and_die_with_their_window() {
    // Before: `AddStructuralRegionOfType` stored any client-chosen id for any window (and window 0 under any id), so each of
    // the refused additions below was stored and the counts were higher.
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1700);
    let (other, other_wid) = client_with_window(&mut server, 1701);
    let range = reserve(&mut server, client, 1700, 100);
    let first = u64::from(word(&range, 12)) | (u64::from(word(&range, 16)) << 32);
    let other_range = reserve(&mut server, other, 1701, 100);
    let other_first = u64::from(word(&other_range, 12)) | (u64::from(word(&other_range, 16)) << 32);
    assert!(other_first >= first + 100, "ranges do not overlap");
    let count = |server: &MachWindowServer<NoPixels>| server.structural_regions().count();
    // An id inside the range, on the sender's window, and on window 0: kept.
    add_region(&mut server, client, 1700, wid, first);
    add_region(&mut server, client, 1700, WindowId::NONE, first + 1);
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
    // A region goes with its window (released through the connection's own socket) and the rest with the connection.
    let _ = server.handle(
        client,
        Header {
            pid: Pid(1700),
            seq: Seq::default(),
        },
        ClientMessage::Release { wid },
        &[],
    );
    assert_eq!(count(&server), 1, "only the window 0 region is left");
    let _ = server.disconnect(client);
    assert_eq!(count(&server), 0);
}

#[test]
fn a_tracking_regions_pressure_configuration_is_checked_and_always_answered() {
    use sugarplum_mig::connection::TrackingRegionSetForceConfig;
    use sugarplum_mig::plist::{Dictionary, Plist, Value};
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
            configuration: configuration.clone(),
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
    use sugarplum_windowserver_mach::limits::{
        MAX_RESERVED_STRUCTURAL_IDS, MAX_STRUCTURAL_REGIONS_PER_CONNECTION,
    };
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 1800);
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
        add_region(&mut server, client, 1800, WindowId::NONE, first + index);
    }
    assert_eq!(
        server.structural_regions().count(),
        MAX_STRUCTURAL_REGIONS_PER_CONNECTION
    );
}

#[test]
fn window_properties_regions_and_blobs_are_bounded_and_a_title_is_cut_like_the_socket_paths() {
    use sugarplum_mig::window::{PropertyValue, SetWindowProperty, SetWindowRegionInline};
    use sugarplum_windowserver_mach::limits::{
        MAX_NAMED_REGIONS_PER_WINDOW, MAX_PROPERTIES_PER_WINDOW, MAX_PROPERTY_BYTES,
    };
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1900);
    let set = |server: &mut MachWindowServer<NoPixels>, key: String, value: PropertyValue| {
        retcode(&ask(
            server,
            client,
            1900,
            40,
            &RequestMessage::encode(&SetWindowProperty { wid, key, value }),
        ))
    };
    for index in 0..MAX_PROPERTIES_PER_WINDOW {
        assert_eq!(
            set(
                &mut server,
                format!("key{index}"),
                PropertyValue::Bool(true)
            ),
            0
        );
    }
    assert_eq!(
        set(&mut server, "one more".into(), PropertyValue::Bool(true)),
        1000
    );
    assert_eq!(
        set(&mut server, "key0".into(), PropertyValue::Bool(false)),
        0,
        "a key that is there may change"
    );
    assert_eq!(
        set(
            &mut server,
            "key1".into(),
            PropertyValue::Other(vec![0; MAX_PROPERTY_BYTES + 1].into())
        ),
        1000
    );
    let region = |name: String| SetWindowRegionInline {
        wid,
        name,
        region: window_region(5, 5),
    };
    for index in 0..MAX_NAMED_REGIONS_PER_WINDOW {
        let answer = ask(
            &mut server,
            client,
            1900,
            41,
            &RequestMessage::encode(&region(format!("r{index}"))),
        );
        assert_eq!(retcode(&answer), 0);
    }
    assert_eq!(
        retcode(&ask(
            &mut server,
            client,
            1900,
            42,
            &RequestMessage::encode(&region("more".into()))
        )),
        1000
    );
    // A title longer than the socket path's text field is cut there, at a character boundary.
    let (client, wid) = client_with_window(&mut server, 1901);
    let long = format!("{}é{}", "a".repeat(22), "b".repeat(20));
    let title = SetWindowProperty {
        wid,
        key: "kCGSWindowTitle".into(),
        value: PropertyValue::String(long),
    };
    assert_eq!(
        retcode(&ask(
            &mut server,
            client,
            1901,
            43,
            &RequestMessage::encode(&title)
        )),
        0
    );
    let (list, _) = server.server().window_list();
    let shown = list["windows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["number"].as_u64() == Some(u64::from(wid.0)))
        .unwrap()["title"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        shown,
        "a".repeat(22),
        "23 bytes would split the two-byte character"
    );
}

#[test]
fn connection_state_is_bounded_and_keyed() {
    use sugarplum_mig::connection::{
        GetConnectionProperty, SetConnectionProperty, SetKeyTranslationTable,
        SetSymbolicHotKeyWithOption,
    };
    use sugarplum_windowserver_mach::limits::{MAX_CONNECTION_PROPERTIES, MAX_KEY_TABLE_BYTES};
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
    let held = server.mach_connection(client).unwrap();
    assert_eq!(held.hot_keys.len(), 1);
    assert_eq!(held.hot_keys[&SymbolicHotKey(0xa3)], [2, 0, 0xa3, 2]);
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
    use sugarplum_mig::connection::AppShowHideOp;
    use sugarplum_mig::session::CreateApplication;
    use sugarplum_windowserver_mach::limits::MAX_SERVICE_REQUESTS_PER_TARGET;
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 2100);
    let create = CreateApplication {
        psn: sugarplum_models::ProcessSerialNumber {
            high: 0,
            low: 0x2f02f,
        },
        pid: Pid(2100),
        name: "Calculator".into(),
        constants: [sugarplum_mig::session::Word(0); 3],
        trailer: [sugarplum_mig::session::Word(0); 3],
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
            .mach_connection(client)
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
            .mach_connection(client)
            .unwrap()
            .service_requests
            .len(),
        MAX_SERVICE_REQUESTS_PER_TARGET
    );
}

#[test]
fn a_show_or_hide_operation_reaches_the_target_as_big_sur_changes_it() {
    use sugarplum_mig::connection::{AppShowHideOp, DequeueHideOrShowServiceReq};
    use sugarplum_mig::session::{CreateApplication, Word};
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
    use sugarplum_mig::connection::IsCursorRegistered;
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

#[test]
fn an_application_psn_must_be_neither_reserved_nor_another_connections() {
    use sugarplum_mig::session::{CreateApplication, Word};
    let mut server = server();
    let (first, _) = client_with_window(&mut server, 2200);
    let (second, _) = client_with_window(&mut server, 2201);
    let create = |pid, low| CreateApplication {
        psn: sugarplum_models::ProcessSerialNumber { high: 0, low },
        pid: Pid(pid),
        name: "App".into(),
        constants: [Word(0); 3],
        trailer: [Word(0); 3],
    };
    // The reserved numbers (kNoProcess, kSystemProcess, kCurrentProcess) are no application's.
    for low in 0..=2 {
        let answer = ask(
            &mut server,
            first,
            2200,
            70,
            &RequestMessage::encode(&create(2200, low)),
        );
        assert_eq!(retcode(&answer), -304, "psn 0:{low}");
    }
    assert_eq!(
        retcode(&ask(
            &mut server,
            first,
            2200,
            71,
            &RequestMessage::encode(&create(2200, 0x2e02e))
        )),
        0
    );
    let answer = ask(
        &mut server,
        second,
        2201,
        72,
        &RequestMessage::encode(&create(2201, 0x2e02e)),
    );
    assert_eq!(retcode(&answer), -304, "first come, first served");
    assert_eq!(
        retcode(&ask(
            &mut server,
            second,
            2201,
            73,
            &RequestMessage::encode(&create(2201, 0x2f02f))
        )),
        0
    );
}

#[test]
fn ordered_state_movement_group_and_property_deletion_answer_as_the_recordings_show() {
    use sugarplum_mig::window::{
        DeleteWindowProperty, GetWindowMovementGroup, OrderFrontConditionally, PropertyValue,
        SetWindowProperty,
    };
    let mut server = server();
    let (client, wid) = shaped_client(&mut server, 2300, 100, 100);
    let ordered = |server: &mut MachWindowServer<NoPixels>| {
        let request = sugarplum_mig::window::WindowIsOrderedIn { wid };
        ask(server, client, 2300, 80, &RequestMessage::encode(&request))[36]
    };
    // A frame arrives before the app orders the window in: stored, not ordered in.
    let presenting = presenter(&mut server, 2300);
    flush(&mut server, presenting, 2300, wid, 100, 100);
    assert_eq!(ordered(&mut server), 0);
    let order = OrderFrontConditionally {
        psn: sugarplum_models::ProcessSerialNumber { high: 0, low: 1 },
        wid,
        event_time: HostTime::default(),
    };
    assert_eq!(
        retcode(&ask(
            &mut server,
            client,
            2300,
            81,
            &RequestMessage::encode(&order)
        )),
        0
    );
    assert_eq!(ordered(&mut server), 1);
    // The movement group is the empty group: 206 of 218 recorded replies are empty and the rest name another window.
    let group = ask(
        &mut server,
        client,
        2300,
        82,
        &RequestMessage::encode(&GetWindowMovementGroup { wid }),
    );
    assert_eq!(
        Message::parse(&group)
            .unwrap()
            .region(0)
            .map_or(0, <[u8]>::len),
        0,
        "the out-of-line array is empty"
    );
    // Deleting a property the server acts on puts the state back: a fade set up and deleted does not fade the order-out.
    let set = |server: &mut MachWindowServer<NoPixels>, key: &str, value| {
        let request = SetWindowProperty {
            wid,
            key: key.into(),
            value,
        };
        assert_eq!(
            retcode(&ask(
                server,
                client,
                2300,
                83,
                &RequestMessage::encode(&request)
            )),
            0
        );
    };
    set(&mut server, "FadeOnOrderOut", PropertyValue::Bool(true));
    set(&mut server, "FadeDuration", PropertyValue::Real(0.236));
    set(
        &mut server,
        "kCGSWindowTitle",
        PropertyValue::String("Calculator".into()),
    );
    for key in ["FadeOnOrderOut", "FadeDuration", "kCGSWindowTitle"] {
        let delete = DeleteWindowProperty {
            wid,
            key: key.into(),
        };
        assert_eq!(
            retcode(&ask(
                &mut server,
                client,
                2300,
                84,
                &RequestMessage::encode(&delete)
            )),
            0
        );
    }
    let _ = server.handle(
        client,
        Header {
            pid: Pid(2300),
            seq: Seq::default(),
        },
        ClientMessage::Order {
            wid,
            place: sugarplum_models::OrderPlace::Out,
            relative_to: WindowId::NONE,
        },
        &[],
    );
    assert!(
        !server.server().fading(),
        "the fade properties are back to their defaults"
    );
    let (list, _) = server.server().window_list();
    assert!(
        list["windows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w["title"].as_str() != Some("Calculator"))
    );
}

fn region_of_bands(bands: i32) -> sugarplum_mig::region::Region<sugarplum_models::WindowLocal> {
    // INT_MIN, an empty first band, then one band of one span per row: 16 bytes for each.
    let mut words: Vec<i32> = vec![i32::MIN, 2, 0];
    for row in 0..bands {
        words.extend([4, 0, 10, row + 1]);
    }
    words.extend([2, i32::MAX]);
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    sugarplum_mig::region::Region::decode(&bytes).unwrap()
}

#[test]
fn shapes_shadow_properties_and_corner_masks_are_bounded() {
    use sugarplum_mig::window::{
        SetWindowCornerMask, SetWindowEventShape, SetWindowOpaqueShape, WindowSetShadowProperties,
    };
    use sugarplum_windowserver_mach::limits::MAX_BLOB_BYTES;
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 2400);
    let mut token = 100;
    let mut status = |server: &mut MachWindowServer<NoPixels>, request: Vec<u8>| {
        token += 1;
        retcode(&ask(server, client, 2400, token, &request))
    };
    let big = region_of_bands(5000);
    assert!(big.encode().len() > MAX_BLOB_BYTES);
    let small = region_of_bands(100);
    for (label, over, under) in [
        (
            "opaque shape",
            RequestMessage::encode(&SetWindowOpaqueShape {
                wid,
                shape: big.clone(),
            }),
            RequestMessage::encode(&SetWindowOpaqueShape {
                wid,
                shape: small.clone(),
            }),
        ),
        (
            "event shape",
            RequestMessage::encode(&SetWindowEventShape {
                wid,
                shape: big.clone(),
            }),
            RequestMessage::encode(&SetWindowEventShape {
                wid,
                shape: small.clone(),
            }),
        ),
        (
            "shadow properties",
            RequestMessage::encode(&WindowSetShadowProperties {
                wid,
                plist: vec![1; MAX_BLOB_BYTES + 1].into(),
            }),
            RequestMessage::encode(&WindowSetShadowProperties {
                wid,
                plist: vec![1; MAX_BLOB_BYTES].into(),
            }),
        ),
        (
            "corner mask",
            RequestMessage::encode(&SetWindowCornerMask {
                wid,
                parameters: vec![0; 44],
                mask: vec![0; MAX_BLOB_BYTES],
            }),
            RequestMessage::encode(&SetWindowCornerMask {
                wid,
                parameters: vec![0; 44],
                mask: vec![0; 1452],
            }),
        ),
    ] {
        assert_eq!(status(&mut server, over), 1000, "{label} over the limit");
        assert_eq!(status(&mut server, under), 0, "{label} under the limit");
    }
    // What was refused was not stored.
    let window = server.mach_window((Pid(2400), wid)).unwrap();
    assert!(window.opaque_shape.encode().len() <= MAX_BLOB_BYTES);
}

/// What a test subscriber saw: the level and message of each event.
#[derive(Clone, Default)]
struct Seen(std::sync::Arc<std::sync::Mutex<Vec<(tracing::Level, String)>>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Seen {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        struct Message(String);
        impl tracing::field::Visit for Message {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "message" {
                    self.0 = format!("{value:?}");
                }
            }
        }
        let mut message = Message(String::new());
        event.record(&mut message);
        self.0
            .lock()
            .unwrap()
            .push((*event.metadata().level(), message.0));
    }
}

#[test]
fn a_warning_a_peer_can_trigger_is_logged_once_per_connection_and_kind_at_warn_and_then_at_debug() {
    use tracing_subscriber::layer::SubscriberExt;
    let seen = Seen::default();
    let subscriber = tracing_subscriber::registry().with(seen.clone());
    tracing::subscriber::with_default(subscriber, || {
        let mut server = server();
        let first = connect(&mut server, 2500, "com.apple.calculator");
        let second = connect(&mut server, 2501, "com.apple.calculator");
        // A routine id the server does not have.
        let unknown = sugarplum_mig::message::MessageBuilder::request(MessageId(29999)).build();
        for (client, pid) in [(first, 2500), (first, 2500), (first, 2500), (second, 2501)] {
            let _ = send(&mut server, client, pid, 5, PortKind::Connection, &unknown);
        }
        // The same kind again on the first connection, on another port: a repeat.
        let _ = send(&mut server, first, 2500, 6, PortKind::Session, &unknown);
    });
    let events = seen.0.lock().unwrap();
    let unknown: Vec<_> = events
        .iter()
        .filter(|(_, message)| message.contains("unknown Mach message id"))
        .collect();
    let levels: Vec<_> = unknown.iter().map(|(level, _)| *level).collect();
    use tracing::Level;
    assert_eq!(
        levels,
        [
            Level::WARN,
            Level::DEBUG,
            Level::DEBUG,
            Level::WARN,
            Level::DEBUG
        ],
        "first connection: warn, debug, debug; second connection: warn; the same kind again: debug. Seen: {events:?}"
    );
}

#[test]
fn a_new_windows_alpha_follows_the_creation_flags_the_recordings_show() {
    use sugarplum_mig::window::{CreateWindow, GetWindowHasAlpha};
    // 0x94: alpha in 40 of 40 recorded windows; 0x20d: none in 8 of 8; 0 (and anything else): none, the default.
    let mut server = server();
    let client = connect(&mut server, 2600, "com.apple.calculator");
    let mut token = 1;
    for (flags, has_alpha) in [(0x94, 1), (0x20d, 0), (0, 0), (0x1234, 0)] {
        token += 1;
        let create = CreateWindow {
            backing: BackingType::Buffered,
            shape: window_region(0, 0).cast_unit(),
            flags,
            tags: WindowTags::default(),
            extra: 0,
        };
        let created = ask(
            &mut server,
            client,
            2600,
            token,
            &RequestMessage::encode(&create),
        );
        let wid = WindowId(u32::from_le_bytes(
            Message::parse(&created).unwrap().body[8..12]
                .try_into()
                .unwrap(),
        ));
        token += 1;
        let answer = ask(
            &mut server,
            client,
            2600,
            token,
            &RequestMessage::encode(&GetWindowHasAlpha { wid }),
        );
        assert_eq!(answer[36], has_alpha, "flags {flags:#x}");
    }
}

/// What the presenter connection was sent in `fx`, as the window ids of its `WindowGone` messages (and a marker for any
/// other message, so an unexpected delivery fails the comparison too).
fn gone_to(fx: &Effects, presenter: ConnectionId) -> Vec<Result<WindowId, String>> {
    presenter_deliveries(fx, presenter)
        .into_iter()
        .map(|message| match message {
            ServerMessage::WindowGone { wid } => Ok(*wid),
            other => Err(format!("{other:?}")),
        })
        .collect()
}

fn release(
    server: &mut MachWindowServer<NoPixels>,
    from: ConnectionId,
    pid: u32,
    wid: WindowId,
) -> Effects {
    server.handle(
        from,
        Header {
            pid: Pid(pid),
            seq: Seq::default(),
        },
        ClientMessage::Release { wid },
        &[],
    )
}

#[test]
fn a_released_mach_window_is_told_to_its_presenter_and_its_file_discarded() {
    // Before: nothing told the presenter, and the file was only unmapped: the assertions on the presenter's deliveries and
    // on the `discard` entry failed.
    let mut server = server();
    let (client, wid) = shaped_client(&mut server, 1700, 100, 100);
    let (_, other) = shaped_client(&mut server, 1701, 100, 100);
    let presenting = presenter(&mut server, 1700);
    let bystander = presenter(&mut server, 1701);
    // The shapes unmapped the (empty) buffers; only what the release does is of interest.
    server.server().backings().0.borrow_mut().clear();
    let fx = release(&mut server, client, 1700, wid);
    assert_eq!(gone_to(&fx, presenting), [Ok(wid)]);
    assert!(
        gone_to(&fx, bystander).is_empty(),
        "another process's presenter is told nothing"
    );
    assert!(server.server().window((Pid(1700), wid)).is_none());
    assert_eq!(
        server.server().backings().0.borrow().as_slice(),
        [("discard", (Pid(1700), wid))]
    );
    // Releasing a window the server no longer has tells no one again.
    let fx = release(&mut server, client, 1700, wid);
    assert!(gone_to(&fx, presenting).is_empty());
    assert!(server.server().window((Pid(1701), other)).is_some());
}

#[test]
fn a_mach_connection_going_away_tells_the_presenter_of_each_of_its_windows() {
    // Before: the presenter was sent nothing when a connection's windows were released at its disconnect.
    let mut server = server();
    let (first, first_window) = shaped_client(&mut server, 1710, 100, 100);
    let (second, second_window) = shaped_client(&mut server, 1710, 100, 100);
    let presenting = presenter(&mut server, 1710);
    server.server().backings().0.borrow_mut().clear();
    // The process still has a connection after the first goes: the presenter stays and hears of that window only.
    let fx = server.disconnect(first);
    assert_eq!(gone_to(&fx, presenting), [Ok(first_window)]);
    assert!(server.is_presenter(presenting));
    // With its last connection the presenter goes too, but it is told first.
    let fx = server.disconnect(second);
    assert_eq!(gone_to(&fx, presenting), [Ok(second_window)]);
    assert!(!server.is_presenter(presenting));
    assert_eq!(
        server.server().backings().0.borrow().as_slice(),
        [
            ("discard", (Pid(1710), first_window)),
            ("discard", (Pid(1710), second_window))
        ]
    );
}

#[test]
fn a_flush_for_a_window_the_server_does_not_have_is_answered_with_window_gone() {
    // Before: the flush was dropped without an answer, so the presenter would send it for ever.
    let mut server = server();
    let (client, wid) = shaped_client(&mut server, 1720, 100, 100);
    let presenting = presenter(&mut server, 1720);
    let flush_message = |wid| ClientMessage::Flush {
        wid,
        size: sugarplum_models::PixelSize::new(100, 100),
        stride: Stride(400),
        generation: 1,
        frame: 1,
    };
    let send_flush = |server: &mut MachWindowServer<NoPixels>, pid: u32, wid| {
        server.handle(
            presenting,
            Header {
                pid: Pid(pid),
                seq: Seq::default(),
            },
            flush_message(wid),
            &[],
        )
    };
    let unknown = WindowId(wid.0 + 90);
    assert_eq!(
        gone_to(&send_flush(&mut server, 1720, unknown), presenting),
        [Ok(unknown)]
    );
    // A window the app released over Mach is unknown from then on (here by the socket's own release).
    let _ = release(&mut server, client, 1720, wid);
    assert_eq!(
        gone_to(&send_flush(&mut server, 1720, wid), presenting),
        [Ok(wid)]
    );
    // A header that names another process is refused without an answer: the presenter presents for one process only.
    assert!(gone_to(&send_flush(&mut server, 4000, unknown), presenting).is_empty());
}

#[test]
fn a_presenter_is_told_nothing_about_windows_that_are_not_a_mach_connections() {
    // A socket-path client of the same process owns a window; its release, its disconnect and a flush that is refused
    // for another reason send the presenter nothing, and the file is unmapped, not discarded, as it always was.
    let mut server = server();
    let (mach, mach_window) = shaped_client(&mut server, 1730, 100, 100);
    let socket = server.connect().unwrap();
    let hello = |server: &mut MachWindowServer<NoPixels>, message| {
        server.handle(
            socket,
            Header {
                pid: Pid(1730),
                seq: Seq(1),
            },
            message,
            &[],
        )
    };
    let _ = hello(&mut server, ClientMessage::Connect);
    let _ = hello(
        &mut server,
        ClientMessage::Create {
            wid: WindowId::NONE,
            rect: DesktopRect::new(0, 0, 300, 200),
            backing_type: BackingType::Buffered,
        },
    );
    let socket_window = server.server().window_list().0["windows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| WindowId(w["number"].as_u64().unwrap() as u32))
        .find(|&wid| wid != mach_window)
        .unwrap();
    let presenting = presenter(&mut server, 1730);
    server.server().backings().0.borrow_mut().clear();
    // A frame of the wrong size for the Mach window is refused, and a refusal is not an answer.
    let fx = server.handle(
        presenting,
        Header {
            pid: Pid(1730),
            seq: Seq::default(),
        },
        ClientMessage::Flush {
            wid: mach_window,
            size: sugarplum_models::PixelSize::new(7, 7),
            stride: Stride(28),
            generation: 1,
            frame: 1,
        },
        &[],
    );
    assert!(presenter_deliveries(&fx, presenting).is_empty());
    // A flush of the socket window is refused for its owner, and the window exists, so it is not "gone" either.
    let fx = server.handle(
        presenting,
        Header {
            pid: Pid(1730),
            seq: Seq::default(),
        },
        ClientMessage::Flush {
            wid: socket_window,
            size: sugarplum_models::PixelSize::new(300, 200),
            stride: Stride(1200),
            generation: 1,
            frame: 1,
        },
        &[],
    );
    assert!(presenter_deliveries(&fx, presenting).is_empty());
    let fx = server.handle(
        socket,
        Header {
            pid: Pid(1730),
            seq: Seq::default(),
        },
        ClientMessage::Release { wid: socket_window },
        &[],
    );
    assert!(presenter_deliveries(&fx, presenting).is_empty());
    let fx = server.disconnect(socket);
    assert!(presenter_deliveries(&fx, presenting).is_empty());
    assert_eq!(
        server.server().backings().0.borrow().as_slice(),
        [("unmap", (Pid(1730), socket_window))]
    );
    // And a process with no presenter has nobody to tell.
    let fx = server.disconnect(mach);
    assert_eq!(gone_to(&fx, presenting), [Ok(mach_window)]);
}

/// An app's thread waits on the semaphore of each `ReenableUpdateForConnectionSync`, for a second if nobody signals it.
#[test]
fn reenabling_updates_signals_the_clients_semaphore_once() {
    let mut server = server();
    let clients = [(41, 7), (42, 8)].map(|(pid, handle)| {
        let client = connect(&mut server, pid, "com.apple.calculator");
        (client, pid, PortHandle(handle))
    });
    let held_back = |server: &MachWindowServer<NoPixels>, client| {
        server.mach_connection(client).unwrap().updates_disabled
    };
    // Every delivery, as who it is for and the handle to signal: the requests are one-way, so nothing else is sent.
    let signals = |fx: &Effects| -> Vec<_> {
        fx.deliveries
            .iter()
            .map(|delivery| match delivery.message {
                ServerMessage::MachSignal { port } => (delivery.to, delivery.pid.0, port),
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
            assert_eq!(signals(&fx), [(client, pid, semaphore)]);
            assert_eq!(held_back(&server, client), left);
        }
        // And one that ends nothing: the client waits all the same.
        let fx = send(&mut server, client, pid, 0, port, &reenable(semaphore));
        assert_eq!(signals(&fx), [(client, pid, semaphore)]);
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
