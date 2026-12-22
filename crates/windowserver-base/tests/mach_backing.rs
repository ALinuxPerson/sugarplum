//! The requests Calculator on Apple's SkyLight makes beyond its window setup: a window's backing from the request for it to
//! the published frame, on-screen window counts, symbolic hot keys, color spaces and deferred ordering.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use sugarplum_mig::backing::{
    FlushRegion, GetWindowBackingInfo, GetWindowBackingPort, SynchronizeWindowBackingStore,
};
use sugarplum_mig::connection::{
    CopyColorSpace, GetOnScreenWindowCount, IsSymbolicHotKeyEnabled, RegisterColorSpace,
    recorded_color_space,
};
use sugarplum_mig::handshake::{ClientFlags, NewConnectionPort};
use sugarplum_mig::message::{Descriptor, Message};
use sugarplum_mig::plist::{Value, write};
use sugarplum_mig::region::Region;
use sugarplum_mig::routine::RequestMessage;
use sugarplum_mig::window::{
    CreateWindow, DoDeferredOrdering, GetWindowHasAlpha, MoveWindowOnMatchingDisplayChangedSeed,
    SetWindowHasAlpha, SetWindowResolution, ShapeWindow, WindowIsOrderedIn,
};
use sugarplum_models::{
    BackingType, ColorSpaceId, ConnectionId, DesktopPoint, DesktopRect, DesktopSize,
    DisplayChangedSeed, DisplayScale, EvdevCode, MemoryAccess, OrderPlace, Pid, PixelScale,
    PixelSize, PortHandle, PortKind, ProcessSerialNumber, Seq, Stride, SymbolicHotKey, WindowBox,
    WindowId, WindowLocal,
};
use sugarplum_protocol::{ClientMessage, Header, ServerMessage};
use sugarplum_windowserver_base::limits::{
    MAX_BACKING_READS_PER_CONNECTION, MAX_COLOR_SPACE_BYTES, MAX_COLOR_SPACES,
};
use sugarplum_windowserver_base::{Backings, Config, Effects, Input, WindowKey, WindowServer};

/// Backings as the compositor keeps them, in memory: stored rows, which a mapping or unmapping replaces.
#[derive(Default)]
struct Pixels(HashMap<WindowKey, (PixelSize, Vec<u8>)>);

impl Backings for Pixels {
    fn map(&mut self, key: WindowKey) {
        self.0.remove(&key);
    }
    fn unmap(&mut self, key: WindowKey) {
        self.0.remove(&key);
    }
    fn store(&mut self, key: WindowKey, size: PixelSize, first_row: u32, rows: &[u8]) {
        let row = size.width as usize * 4;
        let entry = self
            .0
            .entry(key)
            .or_insert_with(|| (size, vec![0; row * size.height as usize]));
        if entry.0 != size {
            *entry = (size, vec![0; row * size.height as usize]);
        }
        let at = row * first_row as usize;
        entry.1[at..at + rows.len()].copy_from_slice(rows);
    }
    fn pixels(&self, key: WindowKey) -> Option<&[u8]> {
        self.0.get(&key).map(|(_, bytes)| bytes.as_slice())
    }
}

type Server = WindowServer<Pixels>;

fn server_at(scale: u32) -> Server {
    let config = Config {
        desktop: DesktopSize::new(1280, 800),
        scale: DisplayScale::new(scale),
        keyboard_layout: "us".to_string(),
        hotkeys: false,
        session_user: sugarplum_mig::connection::SessionUser::default(),
    };
    WindowServer::new(config, Pixels::default())
}

/// A Mach client: its socket and process. `token` numbers its requests.
#[derive(Clone, Copy)]
struct Client {
    id: ConnectionId,
    pid: Pid,
}

fn send(
    server: &mut Server,
    client: Client,
    token: u32,
    port: PortKind,
    payload: &[u8],
) -> Effects {
    let message = ClientMessage::MachRequest {
        port,
        msgh_id: Message::parse(payload).unwrap().header.id,
        len: payload.len() as u32,
    };
    server.handle(
        client.id,
        Header {
            pid: client.pid,
            seq: Seq(token),
        },
        message,
        payload,
    )
}

/// A request on the connection port that wants a reply.
fn call(server: &mut Server, client: Client, request: &impl RequestMessage) -> Effects {
    send(server, client, 9, PortKind::Connection, &request.encode())
}

/// A request on the session port that wants a reply.
fn ask(server: &mut Server, client: Client, request: &impl RequestMessage) -> Vec<u8> {
    reply(&send(
        server,
        client,
        9,
        PortKind::Session,
        &request.encode(),
    ))
}

/// A request without a reply port.
fn tell(server: &mut Server, client: Client, request: &impl RequestMessage) -> Effects {
    send(server, client, 0, PortKind::Connection, &request.encode())
}

fn socket(server: &mut Server, pid: u32) -> Client {
    Client {
        id: server.connect().unwrap(),
        pid: Pid(pid),
    }
}

fn connect(server: &mut Server, pid: u32) -> Client {
    let client = socket(server, pid);
    let hello = NewConnectionPort {
        event_port: PortHandle(3),
        bundle: "com.apple.calculator".into(),
        flags: ClientFlags([0, 0, 1]),
    };
    let _ = send(server, client, 1, PortKind::Session, &hello.encode());
    client
}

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

/// The word at `at` of a reply.
fn word(reply: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(reply[at..at + 4].try_into().unwrap())
}

/// The status of a status-only or failed reply.
fn status(reply: &[u8]) -> i32 {
    assert!(
        !Message::parse(reply).unwrap().header.complex(),
        "a complex reply has no status"
    );
    word(reply, 32) as i32
}

/// The value of a reply of a status and one word.
fn value(reply: &[u8]) -> u32 {
    assert_eq!((reply.len(), status(reply)), (40, 0));
    word(reply, 36)
}

/// The handle of the one port a reply carries.
fn port_of(reply: &[u8]) -> PortHandle {
    let message = Message::parse(reply).unwrap();
    let [Descriptor::Port { handle, .. }] = message.descriptors[..] else {
        panic!("expected one port in {reply:02x?}")
    };
    handle
}

fn region(left: i32, top: i32, right: i32, bottom: i32) -> Region<WindowLocal> {
    Region::from_box(WindowBox::new(
        euclid::point2(left, top),
        euclid::point2(right, bottom),
    ))
}

fn shape(server: &mut Server, client: Client, wid: WindowId, width: i32, height: i32) -> Effects {
    let shape = ShapeWindow {
        wid,
        shape: region(0, 0, width, height),
        mode: 1,
        flag: false,
    };
    call(server, client, &shape)
}

/// A window of `width` by `height` points, not ordered in, made with the flags word of the recorded windows that have
/// alpha.
fn window(server: &mut Server, client: Client, width: i32, height: i32) -> WindowId {
    window_with_flags(server, client, width, height, 0x94)
}

fn window_with_flags(
    server: &mut Server,
    client: Client,
    width: i32,
    height: i32,
    flags: u32,
) -> WindowId {
    let create = CreateWindow {
        backing: BackingType::Buffered,
        shape: region(0, 0, 0, 0).cast_unit(),
        flags,
        tags: 0,
        extra: 0,
    };
    let created = reply(&call(server, client, &create));
    // The id is the first word after the descriptor and the NDR record.
    let wid = WindowId(word(&created, 48));
    let _ = shape(server, client, wid, width, height);
    wid
}

/// A message of the socket protocol, from a Mach client's socket.
fn socket_message(server: &mut Server, client: Client, message: ClientMessage) -> Effects {
    server.handle(
        client.id,
        Header {
            pid: client.pid,
            seq: Seq::default(),
        },
        message,
        &[],
    )
}

fn order(server: &mut Server, client: Client, wid: WindowId, place: OrderPlace) {
    let message = ClientMessage::Order {
        wid,
        place,
        relative_to: WindowId::NONE,
    };
    let _ = socket_message(server, client, message);
}

/// What the server asked the relay to do with memory, without the reply.
fn memory(fx: &Effects) -> Vec<&ServerMessage> {
    fx.deliveries
        .iter()
        .map(|delivery| &delivery.message)
        .filter(|message| {
            matches!(
                message,
                ServerMessage::MachMemoryCreate { .. }
                    | ServerMessage::MachMemoryWrite { .. }
                    | ServerMessage::MachMemoryRead { .. }
                    | ServerMessage::MachMemoryDestroy { .. }
            )
        })
        .collect()
}

/// One read the server asked for.
#[derive(Clone, Copy, Debug)]
struct Read {
    handle: PortHandle,
    offset: u32,
    len: u32,
    token: Seq,
}

fn reads(fx: &Effects) -> Vec<Read> {
    fx.deliveries
        .iter()
        .filter_map(|delivery| match delivery.message {
            ServerMessage::MachMemoryRead {
                handle,
                offset,
                len,
                token,
            } => Some(Read {
                handle,
                offset,
                len,
                token,
            }),
            _ => None,
        })
        .collect()
}

fn destroyed(fx: &Effects) -> Vec<PortHandle> {
    fx.deliveries
        .iter()
        .filter_map(|delivery| match delivery.message {
            ServerMessage::MachMemoryDestroy { handle } => Some(handle),
            _ => None,
        })
        .collect()
}

/// The relay's answer to a read: `len` bytes of `fill`.
fn answer(server: &mut Server, client: Client, read: Read, fill: u8) -> Effects {
    let bytes = vec![fill; read.len as usize];
    server.handle(
        client.id,
        Header {
            pid: Pid::default(),
            seq: read.token,
        },
        ClientMessage::MachMemoryData {
            ok: true,
            len: read.len,
        },
        &bytes,
    )
}

/// `GetWindowBackingPort`: the pixel object's handle, size and bytes per row.
fn backing_port(server: &mut Server, client: Client, wid: WindowId) -> (PortHandle, u64, u32) {
    let reply = reply(&call(server, client, &GetWindowBackingPort { wid }));
    assert_eq!(reply.len(), 64);
    assert_eq!(&reply[61..64], &[0, 0, 0]);
    let size = u64::from(word(&reply, 48)) | (u64::from(word(&reply, 52)) << 32);
    (port_of(&reply), size, word(&reply, 56))
}

fn flush(
    server: &mut Server,
    client: Client,
    wid: WindowId,
    shape: Option<Region<WindowLocal>>,
) -> Effects {
    tell(server, client, &FlushRegion { wid, shape })
}

/// The one read of a flush of rows `top..bottom` of a 10-wide window.
fn flush_rows(
    server: &mut Server,
    client: Client,
    wid: WindowId,
    top: i32,
    bottom: i32,
) -> Effects {
    flush(server, client, wid, Some(region(0, top, 10, bottom)))
}

/// A client with a 10x4 window that has a backing.
fn backed_window() -> (Server, Client, WindowId, PortHandle) {
    let mut server = server_at(1);
    let client = connect(&mut server, 100);
    let wid = window(&mut server, client, 10, 4);
    let (pixels, _, _) = backing_port(&mut server, client, wid);
    (server, client, wid, pixels)
}

#[test]
fn a_backing_port_says_whether_the_window_has_alpha_as_get_window_has_alpha_does() {
    let mut server = server_at(1);
    let client = connect(&mut server, 100);
    let byte = |server: &mut Server, wid| {
        let port = reply(&call(server, client, &GetWindowBackingPort { wid }));
        let has_alpha = reply(&call(server, client, &GetWindowHasAlpha { wid }));
        assert_eq!(u32::from(port[60]), u32::from(has_alpha[36]));
        port[60]
    };
    let set = |server: &mut Server, wid, has_alpha| {
        let _ = call(server, client, &SetWindowHasAlpha { wid, has_alpha });
    };
    // The two ways the recorded windows that asked for a backing came to have alpha, 1 in every reply.
    let made_with_alpha = window_with_flags(&mut server, client, 10, 4, 0x94);
    assert_eq!(byte(&mut server, made_with_alpha), 1);
    let given_alpha = window_with_flags(&mut server, client, 10, 4, 0x20d);
    set(&mut server, given_alpha, true);
    assert_eq!(byte(&mut server, given_alpha), 1);
    set(&mut server, given_alpha, false);
    assert_eq!(byte(&mut server, given_alpha), 0);
    // Any other window has none until it is given one.
    let plain = window_with_flags(&mut server, client, 10, 4, 0);
    assert_eq!(byte(&mut server, plain), 0);
}

#[test]
fn a_backing_goes_from_the_request_for_it_to_a_published_frame() {
    // A display of scale 2 and a window of resolution 1: the client draws one pixel a point, and that is the frame.
    let mut server = server_at(2);
    let client = connect(&mut server, 100);
    let wid = window(&mut server, client, 10, 4);
    let key = (client.pid, wid);

    let fx = call(&mut server, client, &GetWindowBackingInfo { wid });
    let info = port_of(&reply(&fx));
    assert_eq!(reply(&fx).len(), 40);
    assert!(matches!(
        memory(&fx)[..],
        [
            &ServerMessage::MachMemoryCreate { handle, size: 0x1000, access: MemoryAccess::ReadOnly },
            &ServerMessage::MachMemoryWrite { offset: 0, len: 4, .. },
        ] if handle == info
    ));
    let generation = fx
        .deliveries
        .iter()
        .find(|delivery| matches!(delivery.message, ServerMessage::MachMemoryWrite { .. }))
        .map(|delivery| delivery.payload.clone());
    assert_eq!(generation, Some(1u32.to_le_bytes().to_vec()));
    // Asked again, the same page and nothing made.
    let again = call(&mut server, client, &GetWindowBackingInfo { wid });
    assert_eq!((port_of(&reply(&again)), memory(&again).len()), (info, 0));

    let fx = call(&mut server, client, &GetWindowBackingPort { wid });
    let pixels = port_of(&reply(&fx));
    assert_ne!(pixels, info);
    assert!(matches!(
        memory(&fx)[..],
        [&ServerMessage::MachMemoryCreate { handle, size: 0x1000, access: MemoryAccess::ReadWrite }]
            if handle == pixels
    ));
    assert_eq!(backing_port(&mut server, client, wid), (pixels, 0x1000, 40));

    let fx = flush(&mut server, client, wid, None);
    assert!(
        fx.deliveries.len() == 1,
        "a flush has no reply: {:?}",
        fx.deliveries
    );
    let [read] = reads(&fx)[..] else {
        panic!("one read")
    };
    assert_eq!((read.handle, read.offset, read.len), (pixels, 0, 160));
    assert_eq!(server.dirty_windows().count(), 0);

    let fx = answer(&mut server, client, read, 0xff);
    assert!(fx.redraw);
    let win = server.window(key).unwrap();
    assert_eq!(
        (win.backing_size(), win.stride(), win.is_mapped()),
        (PixelSize::new(10, 4), Stride(40), false),
        "stored, and off screen until ordered in"
    );
    assert_eq!(server.dirty_windows().count(), 1);
    assert_eq!(server.backings().pixels(key), Some(&[0xff; 160][..]));
    // The answer to no read changes nothing.
    assert!(!answer(&mut server, client, read, 0x11).redraw);
    assert_eq!(server.backings().pixels(key), Some(&[0xff; 160][..]));
}

#[test]
fn a_published_frame_is_logged_in_the_line_the_harness_reads() {
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let publish = || {
        let (mut server, client, wid, _) = backed_window();
        let fx = flush_rows(&mut server, client, wid, 1, 3);
        let _ = answer(&mut server, client, reads(&fx)[0], 0xff);
        wid
    };
    // The format of `sugarplum-logging`, without the time.
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .without_time()
        .with_writer(move || writer.clone())
        .finish();
    let wid = tracing::subscriber::with_default(subscriber, || {
        // `tracing` keeps a log line disabled if a test on another thread, which has no subscriber, is the first to reach it.
        // After one run every line is known, and the rebuild asks this thread's subscriber about each.
        let _ = publish();
        tracing::callsite::rebuild_interest_cache();
        publish()
    });
    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    // `harness/tests/test-relay-harness.sh` feeds this line to the runner's parser.
    let line = format!(
        "DEBUG sugarplum_windowserver_base::mach::backing: mach backing frame pid=100 wid={} size=10x4 rows=1..3 opaque_pixels=20",
        wid.0
    );
    assert!(
        log.lines().any(|logged| logged.trim_start() == line),
        "{log}"
    );
}

#[test]
fn a_partial_flush_leaves_the_other_rows_alone() {
    let (mut server, client, wid, _) = backed_window();
    let key = (client.pid, wid);
    let fx = flush(&mut server, client, wid, None);
    let _ = answer(&mut server, client, reads(&fx)[0], 0x11);
    let fx = flush_rows(&mut server, client, wid, 1, 2);
    let read = reads(&fx)[0];
    assert_eq!((read.offset, read.len), (40, 40));
    let _ = answer(&mut server, client, read, 0x22);
    let mut want = [0x11; 160];
    want[40..80].fill(0x22);
    assert_eq!(server.backings().pixels(key), Some(&want[..]));
    // An empty region, and one outside the window, read nothing.
    for shape in [region(0, 0, 0, 0), region(0, 10, 10, 20)] {
        assert!(reads(&flush(&mut server, client, wid, Some(shape))).is_empty());
    }
    // A failed or short answer publishes nothing.
    let read = reads(&flush(&mut server, client, wid, None))[0];
    let fx = server.handle(
        client.id,
        Header {
            pid: Pid::default(),
            seq: read.token,
        },
        ClientMessage::MachMemoryData { ok: false, len: 0 },
        &[],
    );
    assert!(!fx.redraw);
    let read = reads(&flush(&mut server, client, wid, None))[0];
    let fx = answer(&mut server, client, Read { len: 4, ..read }, 0x33);
    assert!(!fx.redraw);
    assert_eq!(server.backings().pixels(key), Some(&want[..]));
}

#[test]
fn a_resize_bumps_the_generation_drops_the_pixel_object_and_the_read_in_flight() {
    let mut server = server_at(1);
    let client = connect(&mut server, 100);
    let wid = window(&mut server, client, 10, 4);
    let key = (client.pid, wid);
    let info = port_of(&reply(&call(
        &mut server,
        client,
        &GetWindowBackingInfo { wid },
    )));
    let (pixels, _, _) = backing_port(&mut server, client, wid);
    let read = reads(&flush(&mut server, client, wid, None))[0];

    let writes = |fx: &Effects| -> Vec<(PortHandle, Vec<u8>)> {
        fx.deliveries
            .iter()
            .filter_map(|delivery| match delivery.message {
                ServerMessage::MachMemoryWrite { handle, .. } => {
                    Some((handle, delivery.payload.clone()))
                }
                _ => None,
            })
            .collect()
    };
    // The same size again: nothing.
    assert!(memory(&shape(&mut server, client, wid, 10, 4)).is_empty());
    let fx = shape(&mut server, client, wid, 20, 4);
    assert_eq!(writes(&fx), [(info, 2u32.to_le_bytes().to_vec())]);
    assert_eq!(destroyed(&fx), [pixels]);
    // The write is ahead of the reply, so the client sees the new generation once its request returns.
    assert!(matches!(
        fx.deliveries.last().unwrap().message,
        ServerMessage::MachReply { .. }
    ));

    let fx = answer(&mut server, client, read, 0xff);
    assert!(!fx.redraw);
    assert_eq!(server.backings().pixels(key), None);
    assert_eq!(server.dirty_windows().count(), 0);
    // A flush before the client has asked for the new pixels reads nothing.
    assert!(reads(&flush(&mut server, client, wid, None)).is_empty());
    let (bigger, _, row) = backing_port(&mut server, client, wid);
    assert!(bigger != pixels && row == 80);

    // The resolution changes the pixel size too.
    let resolution = SetWindowResolution {
        wid,
        resolution: PixelScale::new(2.0),
    };
    let fx = call(&mut server, client, &resolution);
    assert_eq!(writes(&fx), [(info, 3u32.to_le_bytes().to_vec())]);
    assert_eq!(destroyed(&fx), [bigger]);
    assert_eq!(backing_port(&mut server, client, wid).2, 160);

    // A window that never asked for a backing costs nothing when it is resized.
    let other = window(&mut server, client, 10, 4);
    assert!(memory(&shape(&mut server, client, other, 30, 30)).is_empty());
}

#[test]
fn flushes_in_flight_are_bounded_and_rows_past_the_bound_wait_as_one_range_for_each_window() {
    let (mut server, client, wid, pixels) = backed_window();
    let second = window(&mut server, client, 10, 4);
    let (second_pixels, _, _) = backing_port(&mut server, client, second);

    // Two in flight, each published.
    let first_two = [
        reads(&flush_rows(&mut server, client, wid, 0, 1))[0],
        reads(&flush_rows(&mut server, client, wid, 1, 2))[0],
    ];
    assert_ne!(first_two[0].token, first_two[1].token);
    let mut sent: Vec<Read> = first_two.to_vec();
    while sent.len() < MAX_BACKING_READS_PER_CONNECTION {
        sent.push(reads(&flush_rows(&mut server, client, wid, 0, 1))[0]);
    }
    // At the bound: nothing is read, and the rows of a window merge.
    assert!(reads(&flush_rows(&mut server, client, wid, 1, 2)).is_empty());
    assert!(reads(&flush_rows(&mut server, client, second, 2, 3)).is_empty());
    assert!(reads(&flush_rows(&mut server, client, wid, 3, 4)).is_empty());

    let fx = answer(&mut server, client, sent[0], 0x11);
    assert!(fx.redraw);
    let [merged] = reads(&fx)[..] else {
        panic!("one waiting read")
    };
    assert_eq!(
        (merged.handle, merged.offset, merged.len),
        (pixels, 40, 120),
        "rows 1..4"
    );
    let [next] = reads(&answer(&mut server, client, sent[1], 0x22))[..] else {
        panic!("the other window's")
    };
    assert_eq!(
        (next.handle, next.offset, next.len),
        (second_pixels, 80, 40)
    );
    assert!(reads(&answer(&mut server, client, sent[2], 0x22)).is_empty());
    let _ = answer(&mut server, client, merged, 0x44);
    let _ = answer(&mut server, client, next, 0x55);
    assert_eq!(
        &server.backings().pixels((client.pid, wid)).unwrap()[40..],
        &[0x44; 120]
    );
}

#[test]
fn synchronizing_reads_the_waiting_rows_ahead_of_its_reply() {
    let (mut server, client, wid, pixels) = backed_window();
    let sync =
        |server: &mut Server, wid| call(server, client, &SynchronizeWindowBackingStore { wid });
    // The read of a flush was sent with the flush, so the relay has copied it before it sees the reply.
    let flushed = flush_rows(&mut server, client, wid, 0, 1);
    assert_eq!(reads(&flushed).len(), 1);
    let fx = sync(&mut server, wid);
    assert_eq!((status(&reply(&fx)), fx.deliveries.len()), (0, 1));

    for _ in 1..MAX_BACKING_READS_PER_CONNECTION {
        let _ = flush_rows(&mut server, client, wid, 0, 1);
    }
    assert!(reads(&flush_rows(&mut server, client, wid, 2, 3)).is_empty());
    let fx = sync(&mut server, wid);
    assert!(
        matches!(
            fx.deliveries[..],
            [ref read, ref done]
                if matches!(read.message, ServerMessage::MachMemoryRead { handle, offset: 80, len: 40, .. } if handle == pixels)
                    && matches!(done.message, ServerMessage::MachReply { .. })
        ),
        "{:?}",
        fx.deliveries
    );
    // A window that does not exist is answered 0 too.
    assert_eq!(status(&reply(&sync(&mut server, WindowId(wid.0 + 40)))), 0);
}

#[test]
fn only_a_windows_owner_gets_its_backing_or_has_its_flushes_read() {
    let (mut server, _, wid, _) = backed_window();
    let other = connect(&mut server, 200);
    let unknown = WindowId(wid.0 + 40);
    for named in [wid, unknown] {
        let info = reply(&call(
            &mut server,
            other,
            &GetWindowBackingInfo { wid: named },
        ));
        let port = reply(&call(
            &mut server,
            other,
            &GetWindowBackingPort { wid: named },
        ));
        assert_eq!((status(&info), status(&port)), (1000, 1000));
        assert!(flush(&mut server, other, named, None).deliveries.is_empty());
    }
    // A window of no size has no pixels to hand out.
    let empty = window(&mut server, other, 0, 0);
    let port = reply(&call(
        &mut server,
        other,
        &GetWindowBackingPort { wid: empty },
    ));
    assert_eq!(status(&port), 1000);
}

#[test]
fn a_backing_over_the_limit_of_a_window_or_a_connection_is_refused() {
    let mut server = server_at(1);
    let client = connect(&mut server, 100);
    let port = |server: &mut Server, wid| {
        let reply = reply(&call(server, client, &GetWindowBackingPort { wid }));
        Message::parse(&reply).unwrap().header.complex()
    };
    // 16 MiB is 2048 by 2048; a row more is over.
    let big = window(&mut server, client, 2048, 2049);
    assert!(!port(&mut server, big));
    let full: Vec<_> = (0..4)
        .map(|_| window(&mut server, client, 2048, 2048))
        .collect();
    for &wid in &full {
        assert!(port(&mut server, wid));
    }
    // Asking again for one that has its object is not counted twice.
    assert!(port(&mut server, full[0]));
    let small = window(&mut server, client, 1, 1);
    assert!(!port(&mut server, small), "64 MiB are held");
    let _ = socket_message(&mut server, client, ClientMessage::Release { wid: full[0] });
    assert!(port(&mut server, small));
}

#[test]
fn a_released_window_and_a_closed_connection_free_the_backing() {
    let (mut server, client, wid, pixels) = backed_window();
    let key = (client.pid, wid);
    let info = port_of(&reply(&call(
        &mut server,
        client,
        &GetWindowBackingInfo { wid },
    )));
    let mut sent: Vec<Read> = Vec::new();
    while sent.len() < MAX_BACKING_READS_PER_CONNECTION {
        sent.push(reads(&flush(&mut server, client, wid, None))[0]);
    }
    let _ = flush(&mut server, client, wid, None);
    let _ = answer(&mut server, client, sent.remove(0), 0x11);
    let fx = socket_message(&mut server, client, ClientMessage::Release { wid });
    assert_eq!(destroyed(&fx), [info, pixels]);
    assert_eq!(server.backings().pixels(key), None);
    // Its answers publish nothing and free their places.
    for read in sent {
        let fx = answer(&mut server, client, read, 0x22);
        assert!(
            !fx.redraw && fx.deliveries.is_empty(),
            "{:?}",
            fx.deliveries
        );
    }
    assert_eq!(server.backings().pixels(key), None);

    let wid = window(&mut server, client, 10, 4);
    let _ = backing_port(&mut server, client, wid);
    let read = reads(&flush(&mut server, client, wid, None))[0];
    let _ = answer(&mut server, client, read, 0x11);
    let fx = server.disconnect(client.id);
    // The relay drops the objects with the socket: nothing is sent to it.
    assert!(
        fx.deliveries
            .iter()
            .all(|delivery| delivery.to != client.id)
    );
    assert_eq!(server.backings().pixels((client.pid, wid)), None);
}

#[test]
fn a_frame_of_the_readback_library_wins_over_what_the_client_flushes() {
    let (mut server, client, wid, _) = backed_window();
    let key = (client.pid, wid);
    let read = reads(&flush(&mut server, client, wid, None))[0];
    let presenter = socket(&mut server, client.pid.0);
    let _ = socket_message(&mut server, presenter, ClientMessage::Present);
    let frame = ClientMessage::Flush {
        wid,
        size: PixelSize::new(10, 4),
        stride: Stride(40),
        generation: 1,
        frame: 1,
    };
    let _ = socket_message(&mut server, presenter, frame);
    // The test's `map` drops what was stored, as opening the library's file does.
    assert_eq!(server.backings().pixels(key), None);
    assert!(!answer(&mut server, client, read, 0xff).redraw);
    assert_eq!(server.backings().pixels(key), None);
    assert!(flush(&mut server, client, wid, None).deliveries.is_empty());
    // With the library gone the client's flushes count again.
    let _ = server.disconnect(presenter.id);
    assert_eq!(reads(&flush(&mut server, client, wid, None)).len(), 1);
}

#[test]
fn on_screen_windows_are_counted_for_a_connection_or_all_and_any_client_may_ask() {
    let mut server = server_at(1);
    let first = connect(&mut server, 100);
    let second = connect(&mut server, 200);
    let count = |server: &mut Server, cid| {
        value(&reply(&call(
            server,
            second,
            &GetOnScreenWindowCount { cid },
        )))
    };
    let windows: Vec<_> = (0..3).map(|_| window(&mut server, first, 10, 4)).collect();
    let other = window(&mut server, second, 10, 4);
    assert_eq!(count(&mut server, ConnectionId(0)), 0, "nothing ordered in");
    for &wid in &windows {
        order(&mut server, first, wid, OrderPlace::Above);
    }
    order(&mut server, first, windows[2], OrderPlace::Out);
    order(&mut server, second, other, OrderPlace::Above);
    // A socket-path window that nobody ordered is on screen once it has a frame.
    let plain = socket(&mut server, 300);
    let header = Header {
        pid: plain.pid,
        seq: Seq(1),
    };
    let _ = server.handle(plain.id, header, ClientMessage::Connect, &[]);
    // Ids are handed out in turn; the server gives a socket window the next one.
    let wid = WindowId(other.0 + 1);
    let create = ClientMessage::Create {
        wid: WindowId::NONE,
        rect: DesktopRect::new(0, 0, 10, 4),
        backing_type: BackingType::Buffered,
    };
    let fx = server.handle(plain.id, header, create, &[]);
    assert!(
        server.window((plain.pid, wid)).is_some(),
        "{:?}",
        fx.deliveries
    );
    let ordered_in = |server: &mut Server| {
        let reply = reply(&call(server, second, &WindowIsOrderedIn { wid }));
        value(&reply)
    };
    assert_eq!(
        (count(&mut server, plain.id), ordered_in(&mut server)),
        (0, 0)
    );
    let flushed = ClientMessage::Flush {
        wid,
        size: PixelSize::new(10, 4),
        stride: Stride(40),
        generation: 1,
        frame: 1,
    };
    let _ = socket_message(&mut server, plain, flushed);
    assert_eq!(
        (count(&mut server, plain.id), ordered_in(&mut server)),
        (1, 1)
    );

    assert_eq!(count(&mut server, first.id), 2);
    assert_eq!(count(&mut server, second.id), 1);
    assert_eq!(count(&mut server, ConnectionId(0)), 4);
    assert_eq!(count(&mut server, ConnectionId(9999)), 0);
}

#[test]
fn symbolic_hot_keys_up_to_0xbd_are_enabled_on_the_session_port_with_or_without_a_connection() {
    let mut server = server_at(1);
    let connected = connect(&mut server, 100);
    let control = socket(&mut server, 200);
    for client in [connected, control] {
        for (hot_key, enabled) in [(0, 1), (0xa4, 1), (0xbd, 1), (0xbe, 0), (u32::MAX, 0)] {
            let answered = ask(
                &mut server,
                client,
                &IsSymbolicHotKeyEnabled {
                    hot_key: SymbolicHotKey(hot_key),
                },
            );
            assert_eq!(value(&answered), enabled, "{hot_key:#x}");
        }
    }
}

#[test]
fn a_registered_color_space_can_be_copied_by_any_client() {
    let mut server = server_at(1);
    let first = connect(&mut server, 100);
    let second = connect(&mut server, 200);
    let control = socket(&mut server, 300);
    let register = |server: &mut Server, client, plist: Vec<u8>| {
        ask(server, client, &RegisterColorSpace { plist })
    };
    let recorded = recorded_color_space(ColorSpaceId(0x7ba0_6ee3))
        .unwrap()
        .to_vec();
    assert_eq!(
        value(&register(&mut server, first, recorded)),
        0x7ba0_6ee3,
        "a recorded one keeps its identifier"
    );
    let plist = write(&Value::Data(vec![5; 100]));
    let id = value(&register(&mut server, first, plist.clone()));
    assert!(![0, 0x7ba0_6ee3, 0xdf7d_28d9].contains(&id));
    assert_eq!(value(&register(&mut server, control, plist.clone())), id);
    let other = write(&Value::Data(vec![6; 100]));
    assert_ne!(value(&register(&mut server, second, other)), id);
    // An empty or unreadable payload.
    for bad in [Vec::new(), b"bplist00 nothing".to_vec()] {
        assert_eq!(status(&register(&mut server, first, bad)), 1000);
    }
    // Another client copies what the first registered, byte for byte.
    for client in [second, control] {
        let copy = ask(
            &mut server,
            client,
            &CopyColorSpace {
                id: ColorSpaceId(id),
            },
        );
        let message = Message::parse(&copy).unwrap();
        assert_eq!(message.region(0), Some(&plist[..]));
    }
}

#[test]
fn the_color_space_registry_is_bounded_in_count_and_bytes() {
    let mut server = server_at(1);
    let client = connect(&mut server, 100);
    let register =
        |server: &mut Server, plist: Vec<u8>| ask(server, client, &RegisterColorSpace { plist });
    // Over the byte bound, alone.
    let huge = write(&Value::Data(vec![0; MAX_COLOR_SPACE_BYTES]));
    assert_eq!(status(&register(&mut server, huge)), 1000);
    let large = write(&Value::Data(vec![1; MAX_COLOR_SPACE_BYTES / 2]));
    assert_ne!(value(&register(&mut server, large.clone())), 0);
    let second = write(&Value::Data(vec![2; MAX_COLOR_SPACE_BYTES / 2]));
    assert_eq!(status(&register(&mut server, second)), 1000, "together");

    let mut server = server_at(1);
    let client = connect(&mut server, 100);
    let register = |server: &mut Server, number: usize| {
        let plist = write(&Value::Integer(number as i64));
        ask(server, client, &RegisterColorSpace { plist })
    };
    for number in 0..MAX_COLOR_SPACES {
        assert_eq!(value(&register(&mut server, number)) as usize, number + 1);
    }
    assert_eq!(status(&register(&mut server, MAX_COLOR_SPACES)), 1000);
    assert_eq!(
        value(&register(&mut server, 0)),
        1,
        "a known one still answers"
    );
}

#[test]
fn deferred_ordering_over_mach_completes_the_owners_pending_click_and_no_one_elses() {
    let mut server = server_at(1);
    let back = connect(&mut server, 100);
    let front = connect(&mut server, 200);
    let shown = |server: &mut Server, client: Client| {
        let wid = window(server, client, 200, 200);
        let (_, _, _) = backing_port(server, client, wid);
        let read = reads(&flush(server, client, wid, None))[0];
        let _ = answer(server, client, read, 0xff);
        order(server, client, wid, OrderPlace::Above);
        server.mark_presented((client.pid, wid));
        wid
    };
    let back_window = shown(&mut server, back);
    let front_window = shown(&mut server, front);
    // The front app is active and its window is moved clear of the other's, where the pointer goes.
    for (client, wid, x) in [(front, front_window, 600), (back, back_window, 100)] {
        let moved = MoveWindowOnMatchingDisplayChangedSeed {
            wid,
            point: DesktopPoint::new(x, 100),
            seed: DisplayChangedSeed(4),
        };
        let _ = tell(&mut server, client, &moved);
    }
    let _ = socket_message(
        &mut server,
        front,
        ClientMessage::ActivatePid {
            target: front.pid,
            options: sugarplum_models::FrontOptions::empty(),
        },
    );
    assert_eq!(server.active_pid(), Some(front.pid));
    let _ = server.input(Input::Motion(DesktopPoint::new(150, 150)), 1);
    let _ = server.input(
        Input::Button {
            code: EvdevCode(272),
            down: true,
        },
        2,
    );
    assert_eq!(server.active_pid(), Some(front.pid), "not at once");

    let deferred = |wid| DoDeferredOrdering {
        psn: ProcessSerialNumber {
            high: 0,
            low: 0x2_f02f,
        },
        force: 0,
        activate: 1,
        wid,
        event_time: 0x0f_91aa_c8cb,
        event_number: 0,
        activation_number: 10,
    };
    // Another connection's window, and one that does not exist: nothing changes, and nothing is replied.
    for wid in [back_window, WindowId(back_window.0 + 40)] {
        let fx = tell(&mut server, front, &deferred(wid));
        assert!(fx.deliveries.is_empty(), "{:?}", fx.deliveries);
        assert_eq!(server.active_pid(), Some(front.pid));
    }
    let _ = tell(&mut server, back, &deferred(back_window));
    assert_eq!(server.active_pid(), Some(back.pid));
}
