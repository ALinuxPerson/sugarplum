//! Calculator's recorded window setup, replayed against the server over the Mach path, and a Mach client next to a
//! socket client.
//!
//! The fixture is `fixtures/calculator-windows.txt`: Calculator's window requests from the Big Sur recording
//! `goal27-mig-paired-3` in the relay's forwarded form (`harness/macos-probe/mig-fixture.py`), each with the reply
//! WindowServer built; recorded bytes only, with the requests the recording cut short listed in its header. Only the
//! window id and the connection id are rewritten, from Big Sur's to the ones this server allocates.

use rustc_hash::FxHashMap;
use sugarplum_mig::message::Message;
use sugarplum_mig::routine::RequestMessage;
use sugarplum_models::{
    BackingType, ColorSpaceId, DesktopPoint, DesktopRect, EventMask, HostTime, MessageId, Pid,
    PixelScale, PortKind, Seq, WindowId, WindowTags,
};
use sugarplum_protocol::{ClientMessage, Header, ServerMessage};
use sugarplum_windowserver_mach::MachWindowServer;

use crate::support::{
    NoPixels, ask, client_window, client_with_window, connect, flush, presenter, recorded, reply,
    retcode, send, server, shaped_client, status, window_region, word,
};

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
    for (token, recorded) in recorded(include_str!("../fixtures/calculator-windows.txt"))
        .iter()
        .enumerate()
    {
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

fn region_of_bands(
    bands: i32,
) -> sugarplum_mig::formats::region::Region<sugarplum_models::WindowLocal> {
    // INT_MIN, an empty first band, then one band of one span per row: 16 bytes for each.
    let mut words: Vec<i32> = vec![i32::MIN, 2, 0];
    for row in 0..bands {
        words.extend([4, 0, 10, row + 1]);
    }
    words.extend([2, i32::MAX]);
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    sugarplum_mig::formats::region::Region::decode(&bytes).unwrap()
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

#[test]
fn an_ordering_group_is_answered_as_recorded() {
    use sugarplum_mig::window::{
        AddWindowToWindowOrderingGroup, GetWindowOrderingGroup, RemoveWindowFromWindowOrderingGroup,
    };
    use sugarplum_models::GroupOrdering;
    let mut server = server();
    // The recorded parent 3f with 47 and 48, and then 49 with 4b on it.
    let (client, parent) = client_with_window(&mut server, 1200);
    let mut window = || client_window(&mut server, client, 1200);
    let [first, second, sheet, menu] = [window(), window(), window(), window()];
    let attach = |wid, parent| AddWindowToWindowOrderingGroup {
        wid,
        ordering: GroupOrdering::Above,
        parent,
    };
    let detach = |wid| RemoveWindowFromWindowOrderingGroup { wid };
    let group = |server: &mut MachWindowServer<NoPixels>, client, pid, wid| -> Vec<WindowId> {
        let request = GetWindowOrderingGroup { wid }.encode();
        let answer = ask(server, client, pid, 5, &request);
        let message = Message::parse(&answer).unwrap();
        let words = message.region(0).unwrap().as_chunks().0.iter();
        words.map(|&id| WindowId(u32::from_le_bytes(id))).collect()
    };
    assert_eq!(group(&mut server, client, 1200, parent), []);
    for wid in [first, second] {
        assert_eq!(status(&mut server, client, 1200, &attach(wid, parent)), 0);
    }
    for wid in [parent, first, second] {
        assert_eq!(
            group(&mut server, client, 1200, wid),
            [second, first, parent]
        );
    }
    for wid in [first, second] {
        assert_eq!(status(&mut server, client, 1200, &detach(wid)), 0);
    }
    assert_eq!(group(&mut server, client, 1200, parent), []);
    for (wid, parent) in [(sheet, parent), (menu, sheet)] {
        assert_eq!(status(&mut server, client, 1200, &attach(wid, parent)), 0);
    }
    assert_eq!(
        group(&mut server, client, 1200, menu),
        [menu, sheet, parent]
    );

    // Any client may ask, but only the owner changes a group, and only with windows of its own.
    let (other, foreign) = client_with_window(&mut server, 1300);
    assert_eq!(group(&mut server, other, 1300, menu), [menu, sheet, parent]);
    assert_ne!(status(&mut server, other, 1300, &detach(menu)), 0);
    assert_ne!(status(&mut server, other, 1300, &attach(menu, foreign)), 0);
    let _ = status(&mut server, client, 1200, &attach(menu, foreign));
    assert_eq!(
        group(&mut server, client, 1200, menu),
        [menu, sheet, parent]
    );
    assert_eq!(group(&mut server, client, 1200, foreign), []);
    let unknown = GetWindowOrderingGroup { wid: WindowId(999) };
    assert_eq!(status(&mut server, client, 1200, &unknown), 1000);
}
