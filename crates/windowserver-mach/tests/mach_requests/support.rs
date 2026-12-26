//! The server, its Mach clients and their requests, for the tests of every module.

use sugarplum_mig::connection::event_stream::{NotificationRecord, StreamRecord};
use sugarplum_mig::connection::{GetPortStreamOutofline, SessionUser};
use sugarplum_mig::handshake::{ClientFlags, NewConnectionPort};
use sugarplum_mig::message::Message;
use sugarplum_mig::routine::RequestMessage;
use sugarplum_mig::window::{OrderWindow, TerminateWindow};
use sugarplum_models::{
    BackingType, ConnectionId, DesktopSize, MessageId, OrderMode, OrderPlace, Pid, PortHandle,
    PortKind, Seq, Stride, WindowId, WindowTags,
};
use sugarplum_protocol::{ClientMessage, Header, ServerMessage};
use sugarplum_windowserver_base::{Backings, Config, WindowKey};
use sugarplum_windowserver_mach::{MachWindowServer, Outgoing};

/// Backings with no pixels, that note which windows were unmapped and which discarded (a Mach window's file goes with it).
#[derive(Clone, Default)]
pub(crate) struct NoPixels(
    pub(crate) std::rc::Rc<std::cell::RefCell<Vec<(&'static str, WindowKey)>>>,
);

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

pub(crate) fn server() -> MachWindowServer<NoPixels> {
    let config = Config {
        desktop: DesktopSize::new(1280, 800),
        scale: sugarplum_models::DisplayScale::new(1),
        hotkeys: false,
    };
    MachWindowServer::new(config, SessionUser::default(), NoPixels::default())
}

pub(crate) fn send(
    server: &mut MachWindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
    token: u32,
    port: PortKind,
    payload: &[u8],
) -> Outgoing {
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
pub(crate) fn reply(fx: &Outgoing) -> Vec<u8> {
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
pub(crate) fn retcode(reply: &[u8]) -> i32 {
    let message = Message::parse(reply).unwrap();
    if message.header.complex() {
        return 0;
    }
    i32::from_le_bytes(reply[32..36].try_into().unwrap())
}

pub(crate) fn connect(
    server: &mut MachWindowServer<NoPixels>,
    pid: u32,
    bundle: &str,
) -> ConnectionId {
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

/// A Mach client with one window.
pub(crate) fn client_with_window(
    server: &mut MachWindowServer<NoPixels>,
    pid: u32,
) -> (ConnectionId, WindowId) {
    let client = connect(server, pid, "com.apple.calculator");
    (client, client_window(server, client, pid))
}

/// A new window of a Mach client.
pub(crate) fn client_window(
    server: &mut MachWindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
) -> WindowId {
    use sugarplum_mig::window::CreateWindow;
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
    WindowId(word(&created, 8))
}

pub(crate) fn word(reply: &[u8], at: usize) -> u32 {
    let body = Message::parse(reply).unwrap().body;
    u32::from_le_bytes(body[at..at + 4].try_into().unwrap())
}

/// A socket that presents for `pid`, and what the server did with its hello.
pub(crate) fn presenter(server: &mut MachWindowServer<NoPixels>, pid: u32) -> ConnectionId {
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

pub(crate) fn flush<B: Backings>(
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

/// Release a window, without asking for the reply.
pub(crate) fn release(
    server: &mut MachWindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
    wid: WindowId,
) -> Outgoing {
    let request = TerminateWindow { wid }.encode();
    send(server, client, pid, 0, PortKind::Connection, &request)
}

/// Order a window with no other to place it against, without asking for the reply.
pub(crate) fn order(
    server: &mut MachWindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
    wid: WindowId,
    place: OrderPlace,
) {
    let request = OrderWindow {
        wid,
        mode: OrderMode::Place(place),
        relative: WindowId::NONE,
    };
    let _ = send(
        server,
        client,
        pid,
        0,
        PortKind::Connection,
        &request.encode(),
    );
}

/// A region of a window of `width` by `height` points, in the window's own coordinates.
pub(crate) fn window_region(
    width: i32,
    height: i32,
) -> sugarplum_mig::formats::region::Region<sugarplum_models::WindowLocal> {
    sugarplum_mig::formats::region::Region::from_box(sugarplum_models::WindowBox::new(
        euclid::point2(0, 0),
        euclid::point2(width, height),
    ))
}

/// A Mach client of `pid` with a window shaped to `width` x `height`.
pub(crate) fn shaped_client(
    server: &mut MachWindowServer<NoPixels>,
    pid: u32,
    width: i32,
    height: i32,
) -> (ConnectionId, WindowId) {
    let (client, wid) = client_with_window(server, pid);
    shape_window(server, client, pid, wid, (width, height));
    (client, wid)
}

pub(crate) fn shape_window(
    server: &mut MachWindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
    wid: WindowId,
    (width, height): (i32, i32),
) {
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
}

pub(crate) fn ask(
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

/// A request as one fixture line gives it.
pub(crate) struct Recorded {
    pub(crate) id: MessageId,
    /// In the relay's forwarded form.
    pub(crate) request: Vec<u8>,
    pub(crate) reply: Vec<u8>,
    /// The position of the connection it came on in the fixture's header, 0 where the fixture has one connection.
    pub(crate) connection: usize,
}

/// The requests of a fixture that `mig-fixture.py` wrote.
pub(crate) fn recorded(fixture: &str) -> Vec<Recorded> {
    let hex = |text: &str| -> Vec<u8> {
        (0..text.len() / 2)
            .map(|at| u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).unwrap())
            .collect()
    };
    fixture
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let mut fields = line.split(' ');
            Recorded {
                id: MessageId(fields.next().unwrap().parse().unwrap()),
                request: hex(fields.next().unwrap()),
                reply: hex(fields.next().unwrap_or("")),
                connection: fields.next().map_or(0, |field| field.parse().unwrap()),
            }
        })
        .collect()
}

/// The connections that a request's effects wake.
pub(crate) fn woken(fx: &Outgoing) -> Vec<ConnectionId> {
    let wakes = |message: &ServerMessage| matches!(message, ServerMessage::MachWake { .. });
    let wakes = fx.deliveries.iter().filter(|sent| wakes(&sent.message));
    wakes.map(|sent| sent.to).collect()
}

/// The records that a connection finds in its event stream.
pub(crate) fn fetch(
    server: &mut MachWindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
) -> Vec<StreamRecord> {
    let answer = ask(server, client, pid, 5, &GetPortStreamOutofline.encode());
    let message = Message::parse(&answer).unwrap();
    StreamRecord::decode_stream(message.region(0).unwrap_or(&[])).unwrap()
}

/// The notifications that a connection finds in its event stream.
pub(crate) fn notifications(
    server: &mut MachWindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
) -> Vec<NotificationRecord> {
    let records = fetch(server, client, pid).into_iter();
    let notifications = records.filter_map(|record| match record {
        StreamRecord::Notification(notification) => Some(notification),
        StreamRecord::Event(_) => None,
    });
    notifications.collect()
}

pub(crate) fn status(
    server: &mut MachWindowServer<NoPixels>,
    client: ConnectionId,
    pid: u32,
    request: &impl RequestMessage,
) -> i32 {
    retcode(&ask(server, client, pid, 5, &request.encode()))
}
