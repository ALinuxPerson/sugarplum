//! The requests Calculator on Apple's SkyLight makes beyond its window setup: a window's backing from the request for it to
//! the published frame, on-screen window counts and lists, symbolic hot keys, color spaces, deferred ordering and the menu bar.

use std::sync::{Arc, Mutex};

use color::{AlphaColor, Rgba8};
use rustc_hash::FxHashMap;
use sugarplum_mig::backing::{
    FlushRegion, GetWindowBackingInfo, GetWindowBackingPort, SynchronizeWindowBackingStore,
};
use sugarplum_mig::connection::event_stream::{FieldId, StreamRecord};
use sugarplum_mig::connection::{
    CopyColorSpace, GetOnScreenWindowCount, GetPortStreamOutofline,
    GetSymbolicHotKeyRepresentation, GetWindowListWithTags, IsSymbolicHotKeyEnabled,
    RegisterColorSpace, SessionUser, recorded_color_space,
};
use sugarplum_mig::formats::plist::{Plist, Value};
use sugarplum_mig::formats::region::Region;
use sugarplum_mig::handshake::{ClientFlags, NewConnectionPort};
use sugarplum_mig::menu_bar::{MenuBar, MenuBarAttributes, MenuBarImage, SetMenuBars};
use sugarplum_mig::message::{Descriptor, Message};
use sugarplum_mig::routine::RequestMessage;
use sugarplum_mig::window::{
    CreateWindow, DoDeferredOrdering, GetWindowHasAlpha, MoveWindowOnMatchingDisplayChangedSeed,
    SetWindowHasAlpha, SetWindowListTags, SetWindowResolution, ShapeWindow, WindowIsOrderedIn,
};
use sugarplum_models::{
    BackingType, ColorSpaceId, ConnectionId, DesktopLength, DesktopPoint, DesktopRect, DesktopSize,
    DisplayChangedSeed, DisplayId, DisplayScale, EvdevCode, EventType, HostTime, MemoryAccess,
    MenuBarRect, MenuBarTitle, OrderPlace, Pid, PixelScale, PixelSize, PortHandle, PortKind,
    ProcessSerialNumber, Seq, SpaceId, Stride, SymbolicHotKey, WindowBox, WindowId, WindowLevel,
    WindowLocal, WindowTags,
};
use sugarplum_protocol::{ClientMessage, Header, ServerMessage};
use sugarplum_windowserver_base::{Backings, Config, Input, WindowKey};
use sugarplum_windowserver_mach::limits::{
    MAX_BACKING_READS_PER_CONNECTION, MAX_COLOR_SPACE_BYTES, MAX_COLOR_SPACES,
};
use sugarplum_windowserver_mach::{MachWindowServer, Outgoing};

/// Backings as the compositor keeps them, in memory: stored rows, which a mapping or unmapping replaces.
#[derive(Default)]
struct Pixels(FxHashMap<WindowKey, (PixelSize, Vec<u8>)>);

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

type Server = MachWindowServer<Pixels>;

fn server_at(scale: u32) -> Server {
    let config = Config {
        desktop: DesktopSize::new(1280, 800),
        scale: DisplayScale::new(scale),
        keyboard_layout: "us".to_string(),
        hotkeys: false,
    };
    MachWindowServer::new(config, SessionUser::default(), Pixels::default())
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
) -> Outgoing {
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
fn call(server: &mut Server, client: Client, request: &impl RequestMessage) -> Outgoing {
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
fn tell(server: &mut Server, client: Client, request: &impl RequestMessage) -> Outgoing {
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

fn reply(fx: &Outgoing) -> Vec<u8> {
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

fn shape(server: &mut Server, client: Client, wid: WindowId, width: i32, height: i32) -> Outgoing {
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
        tags: WindowTags::default(),
        extra: 0,
    };
    let created = reply(&call(server, client, &create));
    // The id is the first word after the descriptor and the NDR record.
    let wid = WindowId(word(&created, 48));
    let _ = shape(server, client, wid, width, height);
    wid
}

/// A message of the socket protocol, from a Mach client's socket.
fn socket_message(server: &mut Server, client: Client, message: ClientMessage) -> Outgoing {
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
    order_against(server, client, wid, place, WindowId::NONE);
}

fn order_against(
    server: &mut Server,
    client: Client,
    wid: WindowId,
    place: OrderPlace,
    relative_to: WindowId,
) {
    let message = ClientMessage::Order {
        wid,
        place,
        relative_to,
    };
    let _ = socket_message(server, client, message);
}

fn activate(server: &mut Server, client: Client) {
    let message = ClientMessage::ActivatePid {
        target: client.pid,
        options: sugarplum_models::FrontOptions::empty(),
    };
    let _ = socket_message(server, client, message);
    assert_eq!(server.server().active_pid(), Some(client.pid));
}

/// What the server asked the relay to do with memory, without the reply.
fn memory(fx: &Outgoing) -> Vec<&ServerMessage> {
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

fn reads(fx: &Outgoing) -> Vec<Read> {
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

fn destroyed(fx: &Outgoing) -> Vec<PortHandle> {
    fx.deliveries
        .iter()
        .filter_map(|delivery| match delivery.message {
            ServerMessage::MachMemoryDestroy { handle } => Some(handle),
            _ => None,
        })
        .collect()
}

/// The relay's answer to a read: `len` bytes of `fill`.
fn answer(server: &mut Server, client: Client, read: Read, fill: u8) -> Outgoing {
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
) -> Outgoing {
    tell(server, client, &FlushRegion { wid, shape })
}

/// The one read of a flush of rows `top..bottom` of a 10-wide window.
fn flush_rows(
    server: &mut Server,
    client: Client,
    wid: WindowId,
    top: i32,
    bottom: i32,
) -> Outgoing {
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
    assert_eq!(server.server().dirty_windows().count(), 0);

    let fx = answer(&mut server, client, read, 0xff);
    assert!(fx.redraw);
    let win = server.server().window(key).unwrap();
    assert_eq!(
        (win.backing_size(), win.stride(), win.is_mapped()),
        (PixelSize::new(10, 4), Stride(40), false),
        "stored, and off screen until ordered in"
    );
    assert_eq!(server.server().dirty_windows().count(), 1);
    assert_eq!(
        server.server().backings().pixels(key),
        Some(&[0xff; 160][..])
    );
    // The answer to no read changes nothing.
    assert!(!answer(&mut server, client, read, 0x11).redraw);
    assert_eq!(
        server.server().backings().pixels(key),
        Some(&[0xff; 160][..])
    );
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
        "DEBUG sugarplum_windowserver_mach::backing: mach backing frame pid=100 wid={} size=10x4 rows=1..3 opaque_pixels=20",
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
    assert_eq!(server.server().backings().pixels(key), Some(&want[..]));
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
    assert_eq!(server.server().backings().pixels(key), Some(&want[..]));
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

    let writes = |fx: &Outgoing| -> Vec<(PortHandle, Vec<u8>)> {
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
    assert_eq!(server.server().backings().pixels(key), None);
    assert_eq!(server.server().dirty_windows().count(), 0);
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
        &server
            .server()
            .backings()
            .pixels((client.pid, wid))
            .unwrap()[40..],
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
    // The page that `CreateWindow` answered with goes too.
    let gone = destroyed(&fx);
    assert_eq!((gone.len(), &gone[1..]), (3, &[info, pixels][..]));
    assert_eq!(server.server().backings().pixels(key), None);
    // Its answers publish nothing and free their places.
    for read in sent {
        let fx = answer(&mut server, client, read, 0x22);
        assert!(
            !fx.redraw && fx.deliveries.is_empty(),
            "{:?}",
            fx.deliveries
        );
    }
    assert_eq!(server.server().backings().pixels(key), None);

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
    assert_eq!(server.server().backings().pixels((client.pid, wid)), None);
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
    assert_eq!(server.server().backings().pixels(key), None);
    assert!(!answer(&mut server, client, read, 0xff).redraw);
    assert_eq!(server.server().backings().pixels(key), None);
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
        server.server().window((plain.pid, wid)).is_some(),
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

/// The words of a reply after its NDR record.
fn words(reply: &[u8]) -> Vec<u32> {
    (32..reply.len())
        .step_by(4)
        .map(|at| word(reply, at))
        .collect()
}

/// Every on-screen window of a connection.
const fn on_screen(cid: ConnectionId) -> GetWindowListWithTags {
    GetWindowListWithTags {
        cid,
        max: 100,
        on_screen: true,
        any_set: WindowTags::from_low_u64(0),
        any_clear: WindowTags::from_low_u64(0),
    }
}

/// The windows `GetWindowListWithTags` lists: the ids between a status of 0 and the two counts.
fn listed(server: &mut Server, client: Client, request: &GetWindowListWithTags) -> Vec<WindowId> {
    let words = words(&reply(&call(server, client, request)));
    let [0, count, ref ids @ .., again] = words[..] else {
        panic!("{words:x?}")
    };
    assert_eq!((count, again), (ids.len() as u32, ids.len() as u32));
    ids.iter().copied().map(WindowId).collect()
}

#[test]
fn the_window_list_is_the_counted_windows_front_to_back_with_or_without_a_frame() {
    let mut server = server_at(1);
    let first = connect(&mut server, 100);
    let second = connect(&mut server, 200);
    let [parent, sibling, dock, menu, child, out] =
        [(); 6].map(|()| window(&mut server, first, 10, 4));
    let other = window(&mut server, second, 10, 4);
    for (wid, level) in [(dock, WindowLevel::Dock), (menu, WindowLevel::PopUpMenu)] {
        let _ = socket_message(&mut server, first, ClientMessage::Level { wid, level });
    }
    for wid in [menu, dock, parent, sibling, out] {
        order(&mut server, first, wid, OrderPlace::Above);
        server.mark_presented((first.pid, wid));
    }
    order(&mut server, second, other, OrderPlace::Above);
    order(&mut server, first, out, OrderPlace::Out);
    // Above its parent, below the parent's sibling, and never given a frame.
    order_against(&mut server, first, child, OrderPlace::Above, parent);

    let mut list = |request| listed(&mut server, second, &request);
    let front_to_back = [menu, dock, sibling, child, parent];
    assert_eq!(list(on_screen(first.id)), front_to_back);
    assert_eq!(list(on_screen(second.id)), [other]);
    assert_eq!(
        list(on_screen(ConnectionId(0))),
        [menu, dock, other, sibling, child, parent]
    );
    assert_eq!(list(on_screen(ConnectionId(9999))), []);
    // The maximum keeps the front ones.
    for (max, kept) in [(0, 0), (1, 1), (4, 4), (5, 5), (u32::MAX, 5)] {
        let request = GetWindowListWithTags {
            max,
            ..on_screen(first.id)
        };
        assert_eq!(list(request), front_to_back[..kept], "at most {max}");
    }
    // The others: ordered out, and never ordered in.
    let off_screen = |cid| GetWindowListWithTags {
        on_screen: false,
        ..on_screen(cid)
    };
    assert_eq!(list(off_screen(first.id)), [out]);
    assert_eq!(list(off_screen(second.id)), []);
    let hidden = window(&mut server, second, 10, 4);
    assert_eq!(
        listed(&mut server, second, &off_screen(second.id)),
        [hidden]
    );

    for (cid, count) in [(first.id, 5), (second.id, 1), (ConnectionId(0), 6)] {
        let counted = value(&reply(&call(
            &mut server,
            second,
            &GetOnScreenWindowCount { cid },
        )));
        assert_eq!(counted, count, "{cid:?}");
    }
}

#[test]
fn the_window_list_takes_any_one_set_bit_of_one_mask_and_any_one_clear_bit_of_the_other() {
    let mut server = server_at(1);
    let client = connect(&mut server, 100);
    let [both, low, high, none] = [(); 4].map(|()| {
        let wid = window(&mut server, client, 10, 4);
        order(&mut server, client, wid, OrderPlace::Below);
        wid
    });
    for (wid, tags) in [(both, 0b11), (low, 0b01), (high, 0x100_0000_0000)] {
        let tags = SetWindowListTags {
            windows: vec![wid],
            tags: WindowTags::from_low_u64(tags),
            clear: false,
        };
        let _ = call(&mut server, client, &tags);
    }
    let mut list = |any_set, any_clear| {
        let request = GetWindowListWithTags {
            any_set: WindowTags::from_low_u64(any_set),
            any_clear: WindowTags::from_low_u64(any_clear),
            ..on_screen(client.id)
        };
        listed(&mut server, client, &request)
    };
    assert_eq!(list(0, 0), [both, low, high, none]);
    // Bit 2 is set in none of them: one of the two bits is enough.
    assert_eq!(list(0b110, 0), [both]);
    assert_eq!(list(0b011, 0), [both, low]);
    assert_eq!(list(0x100_0000_0000, 0), [high]);
    assert_eq!(list(0b100, 0), []);
    // `low` has one of the two bits clear, which is enough.
    assert_eq!(list(0, 0b11), [low, high, none]);
    assert_eq!(list(0, 0b01), [high, none]);
    assert_eq!(list(0, 0x100_0000_0000), [both, low, none]);
    assert_eq!(list(0b01, 0b10), [low]);
}

#[test]
fn a_symbolic_hot_keys_representation_is_its_default_on_the_session_port_with_or_without_a_connection()
 {
    let mut server = server_at(1);
    let connected = connect(&mut server, 100);
    let control = socket(&mut server, 200);
    for client in [connected, control] {
        let mut asked = |hot_key| {
            let request = GetSymbolicHotKeyRepresentation {
                hot_key: SymbolicHotKey(hot_key),
            };
            words(&ask(&mut server, client, &request))
        };
        assert_eq!(
            asked(0xa4),
            [0, 0xa4, 0x1e_0000, 0x80_0000, 0, 0, 0, 0, 0, 0, 0, 8, 3, 0]
        );
        // Known to Apple's server, and not to this one yet.
        for hot_key in [0, 0x3b, 0xbd] {
            assert_eq!(asked(hot_key), [1000], "{hot_key:#x}");
        }
        for hot_key in [0xbe, u32::MAX] {
            assert_eq!(asked(hot_key), [1007], "{hot_key:#x}");
        }
    }
}

/// A `SetMenuBars` like the recorded ones: one bar with this image window, and a title highlighted at `highlight` if a menu
/// is open.
fn menu_bars(image: WindowId, highlight: Option<f64>) -> SetMenuBars {
    let title = |x| MenuBarTitle::new(euclid::point2(x, 0.0), euclid::size2(52.0, 24.0));
    let null = MenuBarTitle::new(
        euclid::point2(f64::INFINITY, f64::INFINITY),
        euclid::Size2D::zero(),
    );
    SetMenuBars {
        bars: vec![MenuBar {
            image: MenuBarImage {
                window: image,
                ..MenuBarImage::default()
            },
            inactive_image: MenuBarImage::default(),
            flags: 2,
            display: DisplayId(0x5b81_c5c0),
            space: SpaceId(0),
            reveal: 1.0,
            reveal_duration: 0.0,
            available_space: Some(DesktopLength::new(844)),
            titles: [highlight.map_or(null, title), null],
        }],
        attributes: MenuBarAttributes {
            full_screen_fill_window: WindowId::NONE,
            full_screen_apple_window: WindowId::NONE,
            filter: 0,
            active_material: -1,
            inactive_material: -1,
            title_material: -1,
            title_tint: AlphaColor::new([0.0, 0.439_215_7, 0.960_784_3, 1.0]),
            hidden_userspace_bar: false,
            rtl: false,
            increased_contrast: false,
            reduce_transparency: true,
        },
    }
}

/// What the server's menu bar shows: the image window and the highlighted title.
fn shown_bar(server: &Server) -> (Option<WindowKey>, Option<MenuBarRect>) {
    let view = server.server().menu_bar();
    (view.image, view.highlight)
}

const fn title(x: f32) -> Option<MenuBarRect> {
    Some(MenuBarRect {
        x,
        y: 0.0,
        width: 52.0,
        height: 24.0,
    })
}

#[test]
fn the_front_apps_menu_bar_over_mach_is_the_one_shown() {
    let mut server = server_at(1);
    let front = connect(&mut server, 100);
    let back = connect(&mut server, 200);
    // Neither image window is ever ordered in.
    let image = window(&mut server, front, 1280, 24);
    let back_image = window(&mut server, back, 1280, 24);
    activate(&mut server, front);
    assert_eq!(shown_bar(&server), (None, None));

    let fx = tell(&mut server, front, &menu_bars(image, Some(158.0)));
    assert!(fx.redraw);
    assert!(fx.deliveries.is_empty(), "{:?}", fx.deliveries);
    assert_eq!(shown_bar(&server), (Some((front.pid, image)), title(158.0)));
    assert_eq!(
        server.server().menu_bar().tint.map(Rgba8::to_u8_array),
        Some([0, 112, 245, 255])
    );
    // The same again changes nothing.
    assert!(!tell(&mut server, front, &menu_bars(image, Some(158.0))).redraw);

    // A background app's bar is kept, and shown once the app is in front.
    assert!(!tell(&mut server, back, &menu_bars(back_image, Some(20.0))).redraw);
    assert_eq!(shown_bar(&server), (Some((front.pid, image)), title(158.0)));
    assert!(tell(&mut server, front, &menu_bars(image, None)).redraw);
    assert_eq!(shown_bar(&server), (Some((front.pid, image)), None));
    activate(&mut server, back);
    assert_eq!(
        shown_bar(&server),
        (Some((back.pid, back_image)), title(20.0))
    );
}

#[test]
fn a_press_on_the_menu_bar_is_an_event_of_its_mach_owner_for_the_servers_bar_window() {
    let mut server = server_at(1);
    let front = connect(&mut server, 100);
    let back = connect(&mut server, 200);
    let image = window(&mut server, front, 1280, 24);
    activate(&mut server, front);
    let _ = tell(&mut server, front, &menu_bars(image, None));
    let fetch = |server: &mut Server, client| {
        let answered = reply(&call(server, client, &GetPortStreamOutofline));
        let message = Message::parse(&answered).unwrap();
        StreamRecord::decode_stream(message.region(0).unwrap()).unwrap()
    };
    let _ = server.input(
        Input::Motion(DesktopPoint::new(170, 10)),
        HostTime::from_nanos(1),
    );
    let _ = (fetch(&mut server, front), fetch(&mut server, back));
    let _ = server.input(
        Input::Button {
            code: EvdevCode(272),
            down: true,
        },
        HostTime::from_nanos(2),
    );
    let records = fetch(&mut server, front);
    let [event] = records
        .iter()
        .filter_map(StreamRecord::as_event)
        .collect::<Vec<_>>()[..]
    else {
        panic!("{records:?}")
    };
    // A left mouse-down for window 3, `WindowId::MENU_BAR`.
    assert_eq!(event.event_type(), Some(EventType::LEFT_MOUSE_DOWN));
    assert_eq!(event.get_int(FieldId::WINDOW), Some(3));
    assert_eq!(event.get_int(FieldId::OWNER_CONNECTION), Some(front.id.0));
    assert!(fetch(&mut server, back).is_empty());
}

#[test]
fn a_registered_color_space_can_be_copied_by_any_client() {
    let mut server = server_at(1);
    let first = connect(&mut server, 100);
    let second = connect(&mut server, 200);
    let control = socket(&mut server, 300);
    let register = |server: &mut Server, client, color_space| {
        ask(server, client, &RegisterColorSpace { color_space })
    };
    let recorded = recorded_color_space(ColorSpaceId(0x7ba0_6ee3)).unwrap();
    assert_eq!(
        value(&register(&mut server, first, recorded)),
        0x7ba0_6ee3,
        "a recorded one keeps its identifier"
    );
    let plist = Plist::write(&Value::Data(vec![5; 100]));
    let id = value(&register(&mut server, first, plist.clone().into()));
    assert!(![0, 0x7ba0_6ee3, 0xdf7d_28d9].contains(&id));
    assert_eq!(
        value(&register(&mut server, control, plist.clone().into())),
        id
    );
    let other = Plist::write(&Value::Data(vec![6; 100]));
    assert_ne!(value(&register(&mut server, second, other.into())), id);
    // An empty or unreadable payload.
    for bad in [Plist::default(), Plist::from_static(b"bplist00 nothing")] {
        assert_eq!(status(&register(&mut server, first, bad.into())), 1000);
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
        assert_eq!(message.region(0), Some(plist.as_bytes()));
    }
}

#[test]
fn the_color_space_registry_is_bounded_in_count_and_bytes() {
    let mut server = server_at(1);
    let client = connect(&mut server, 100);
    let register = |server: &mut Server, plist: Plist| {
        let color_space = plist.into();
        ask(server, client, &RegisterColorSpace { color_space })
    };
    // Over the byte bound, alone.
    let huge = Plist::write(&Value::Data(vec![0; MAX_COLOR_SPACE_BYTES]));
    assert_eq!(status(&register(&mut server, huge)), 1000);
    let large = Plist::write(&Value::Data(vec![1; MAX_COLOR_SPACE_BYTES / 2]));
    assert_ne!(value(&register(&mut server, large.clone())), 0);
    let second = Plist::write(&Value::Data(vec![2; MAX_COLOR_SPACE_BYTES / 2]));
    assert_eq!(status(&register(&mut server, second)), 1000, "together");

    let mut server = server_at(1);
    let client = connect(&mut server, 100);
    let register = |server: &mut Server, number: usize| {
        let color_space = Plist::write(&Value::from(number as i64)).into();
        ask(server, client, &RegisterColorSpace { color_space })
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
    activate(&mut server, front);
    let _ = server.input(
        Input::Motion(DesktopPoint::new(150, 150)),
        HostTime::from_nanos(1),
    );
    let _ = server.input(
        Input::Button {
            code: EvdevCode(272),
            down: true,
        },
        HostTime::from_nanos(2),
    );
    assert_eq!(server.server().active_pid(), Some(front.pid), "not at once");

    let deferred = |wid| DoDeferredOrdering {
        psn: ProcessSerialNumber {
            high: 0,
            low: 0x2_f02f,
        },
        force: 0,
        activate: 1,
        wid,
        event_time: HostTime::from_nanos(0x0f_91aa_c8cb),
        event_number: 0,
        activation_number: 10,
    };
    // Another connection's window, and one that does not exist: nothing changes, and nothing is replied.
    for wid in [back_window, WindowId(back_window.0 + 40)] {
        let fx = tell(&mut server, front, &deferred(wid));
        assert!(fx.deliveries.is_empty(), "{:?}", fx.deliveries);
        assert_eq!(server.server().active_pid(), Some(front.pid));
    }
    let _ = tell(&mut server, back, &deferred(back_window));
    assert_eq!(server.server().active_pid(), Some(back.pid));
}
