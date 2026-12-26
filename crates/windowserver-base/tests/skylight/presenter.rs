//! Presenters: which frames of a readback library are taken, and what it is told about its windows.

use rustc_hash::FxHashMap;
use sugarplum_ipc::{ClientMessage, ServerMessage};
use sugarplum_models::{
    BackingType, BufferGeneration, ConnectionId, DesktopPoint, DesktopSize, FrameNumber, HostTime,
    Pid, PixelScale, PortHandle, PortKind, Seq, Stride, WindowId, WindowTags,
};
use sugarplum_skylight_protocol::handshake::{ClientFlags, NewConnectionPort};
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::SessionUser;
use sugarplum_windowserver_base::{Backings, Config, Outgoing, WindowKey, WindowServer};

use crate::support::{
    NoPixels, client_with_window, connect, flush, presenter, release, reply, retcode, send, server,
    shaped_client, window_region,
};

#[test]
fn a_presenter_publishes_frames_of_its_own_process_windows_and_no_others() {
    use sugarplum_skylight_protocol::window::ShapeWindow;
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1000);
    let (other_client, other) = client_with_window(&mut server, 1001);
    // Shape both windows as Calculator does after creating them at 0x0.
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
    flush(&mut server, presenting, wid, 232, 321);
    assert_eq!(
        server.window((Pid(1000), wid)).unwrap().backing_size(),
        sugarplum_models::PixelSize::new(232, 321)
    );
    // A frame for another process's window is refused: the presenter presents for 1000 only.
    flush(&mut server, presenting, other, 232, 321);
    assert_eq!(
        server.window((Pid(1001), other)).unwrap().backing_size(),
        sugarplum_models::PixelSize::default()
    );
    // Nor can it name a window of its own pid that it does not have, or send anything but frames.
    flush(&mut server, presenting, WindowId(9999), 10, 10);
    let fx = release(&mut server, presenting, 1000, wid);
    assert!(fx.deliveries.is_empty());
    assert!(
        server.window((Pid(1000), wid)).is_some(),
        "a presenter cannot release windows"
    );
    // A process with no connection cannot present, and an app's own socket cannot become a presenter.
    let stranger = presenter(&mut server, 4242);
    assert!(!server.is_presenter(stranger));
    let app_socket = |server: &mut WindowServer<NoPixels>| {
        let _ = server.handle(client, ClientMessage::Present { pid: Pid(1000) });
        server.is_presenter(client)
    };
    assert!(!app_socket(&mut server));
    // When the app's connection goes, its windows go with it, presenter or not.
    let _ = server.disconnect(client);
    assert!(server.window((Pid(1000), wid)).is_none());
    // And the presenter's own disconnect leaves other windows alone.
    let _ = server.disconnect(presenting);
    assert!(server.window((Pid(1001), other)).is_some());
}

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
        let path = sugarplum_paths::backing(key.0, key.1).into_path_buf();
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
fn import_dirty(server: &mut WindowServer<Files>) -> Vec<WindowKey> {
    let dirty: Vec<WindowKey> = server
        .dirty_windows()
        .map(sugarplum_windowserver_base::Window::key)
        .collect();
    let mut imported = Vec::new();
    for key in dirty {
        let (Some(win), Some(pixels)) = (server.window(key), server.backings().pixels(key)) else {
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

fn presenter_deliveries(fx: &Outgoing, presenter: ConnectionId) -> Vec<&ServerMessage> {
    fx.deliveries
        .iter()
        .filter(|delivery| delivery.to == presenter)
        .map(|delivery| &delivery.message)
        .collect()
}

#[test]
fn a_frame_reaches_the_screen_only_at_the_backing_size_the_server_expects() {
    use sugarplum_skylight_protocol::window::{
        MoveWindowOnMatchingDisplayChangedSeed, OrderFrontConditionally, ShapeWindow,
    };
    // A display whose scale is 2, as the Debian VM's compositor had: a window's backing is twice its size even though the
    // app's layer says 1.
    let files = Files::default();
    let config = Config {
        desktop: DesktopSize::new(1280, 800),
        scale: sugarplum_models::DisplayScale::new(2),
        hotkeys: false,
    };
    let mut server = WindowServer::new(config, SessionUser::default(), files.clone());
    let pid = 87;
    let call = |server: &mut WindowServer<Files>, client, token, port, payload: &[u8]| {
        let message = ClientMessage::MachRequest {
            pid: Pid(pid),
            token: Some(Seq(token)),
            port,
            msgh_id: Message::parse(payload).unwrap().header.id,
            payload: payload.to_vec(),
        };
        server.handle(client, message)
    };
    let client = server.connect(None).unwrap();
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
    let create = sugarplum_skylight_protocol::window::CreateWindow {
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
    let rect = server.window(key).unwrap().rect();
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
    let presenting = server.connect(Some(Pid(pid))).unwrap();
    let fx = server.handle(presenting, ClientMessage::Present { pid: Pid(pid) });
    let sent = presenter_deliveries(&fx, presenting);
    let [ServerMessage::PresenterAttached { display }] = sent[..] else {
        panic!("expected the display, got {sent:?}")
    };
    assert_eq!(display.scale_factor(), 2);
    // The size the library chooses from that reply is the size the server will take.
    let wanted = sugarplum_models::display::backing_size(
        DesktopSize::new(232, 321),
        display.window_scale(PixelScale::new(1.0)),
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
    let flush = |server: &mut WindowServer<Files>, width, height| {
        let message = ClientMessage::Flush {
            wid,
            size: sugarplum_models::PixelSize::new(width, height),
            stride: Stride(width * 4),
            generation: BufferGeneration(1),
            frame: FrameNumber(1),
        };
        server.handle(presenting, message)
    };
    let fx = flush(&mut server, 232, 321);
    assert!(
        presenter_deliveries(&fx, presenting).is_empty(),
        "a refused frame is not acknowledged"
    );
    assert!(files.0.borrow().opened.is_empty());
    assert!(import_dirty(&mut server).is_empty());
    assert_eq!(server.window_list().0["windows"][0]["onscreen"], false);
    // At the backing size it is accepted and acknowledged: the server opens the window's file, and the import puts it on screen.
    stage(464, 642);
    let fx = flush(&mut server, 464, 642);
    let sent = presenter_deliveries(&fx, presenting);
    assert!(
        matches!(sent[..], [&ServerMessage::FrameAccepted { wid: accepted, generation: BufferGeneration(1), frame: FrameNumber(1) }] if accepted == wid),
        "{sent:?}"
    );
    let expected_path = sugarplum_paths::backing(Pid(pid), wid)
        .into_path_buf()
        .display()
        .to_string();
    assert!(
        expected_path.ends_with(&format!("{pid}-{}.shm", wid.0)),
        "{expected_path}"
    );
    assert_eq!(files.0.borrow().opened, [(key, expected_path)]);
    assert_eq!(import_dirty(&mut server), [key]);
    let (list, _) = server.window_list();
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

fn present(server: &mut WindowServer<NoPixels>, socket: ConnectionId, pid: u32) {
    let _ = server.handle(socket, ClientMessage::Present { pid: Pid(pid) });
}

fn flush_with_stride(
    server: &mut WindowServer<NoPixels>,
    from: ConnectionId,
    wid: WindowId,
    (width, height): (u32, u32),
    stride: Stride,
) {
    let message = ClientMessage::Flush {
        wid,
        size: sugarplum_models::PixelSize::new(width, height),
        stride,
        generation: BufferGeneration(1),
        frame: FrameNumber(1),
    };
    let _ = server.handle(from, message);
}

#[test]
fn a_client_presents_only_for_the_process_that_opened_its_socket() {
    let mut server = server();
    for pid in [1350, 1351] {
        let _ = connect(&mut server, pid, "com.apple.calculator");
    }
    // Another process's pid, one of an unknown process, and pid 0, which stands for no process, say nothing.
    for (peer, pid) in [(Some(1350), 1351), (None, 1350), (None, 0), (Some(0), 0)] {
        let socket = server.connect(peer.map(Pid)).unwrap();
        let fx = server.handle(socket, ClientMessage::Present { pid: Pid(pid) });
        let sent = presenter_deliveries(&fx, socket);
        assert_eq!(
            sent,
            [&ServerMessage::PresenterRefused],
            "{peer:?} for {pid}"
        );
        assert!(!server.is_presenter(socket));
    }
    // A refused client can still say the right one.
    let socket = server.connect(Some(Pid(1350))).unwrap();
    present(&mut server, socket, 1351);
    present(&mut server, socket, 1350);
    assert!(server.is_presenter(socket));
}

#[test]
fn a_presenter_is_bound_once_and_there_is_one_per_process() {
    // Before: a second `Present` from a presenter re-bound it to the pid in the new one, and a second socket could
    // present for the same pid; both assertions on `is_presenter` and the other process's window failed.
    let mut server = server();
    let (_, first) = shaped_client(&mut server, 1300, 100, 100);
    let (_, second) = shaped_client(&mut server, 1301, 100, 100);
    let presenting = presenter(&mut server, 1300);
    assert!(server.is_presenter(presenting));
    // Re-presenting for another process changes nothing.
    present(&mut server, presenting, 1301);
    flush(&mut server, presenting, second, 100, 100);
    assert_eq!(
        server.window((Pid(1301), second)).unwrap().backing_size(),
        sugarplum_models::PixelSize::default()
    );
    flush(&mut server, presenting, first, 100, 100);
    assert_eq!(
        server.window((Pid(1300), first)).unwrap().backing_size(),
        sugarplum_models::PixelSize::new(100, 100)
    );
    // A second socket cannot present for the same process.
    let again = presenter(&mut server, 1300);
    assert!(!server.is_presenter(again));
}

#[test]
fn a_frame_for_a_window_that_is_not_ordered_in_is_stored_and_does_not_show_it() {
    use sugarplum_skylight_protocol::window::OrderFrontConditionally;
    let mut server = server();
    let (client, wid) = shaped_client(&mut server, 1400, 100, 100);
    let presenting = presenter(&mut server, 1400);
    flush(&mut server, presenting, wid, 100, 100);
    let window = server.window((Pid(1400), wid)).unwrap();
    assert_eq!(
        window.backing_size(),
        sugarplum_models::PixelSize::new(100, 100),
        "the frame is stored"
    );
    assert!(
        !window.is_ordered_in(),
        "a frame does not order a window in"
    );
    // Ordering it in shows it, with the stored frame.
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
    assert!(server.window((Pid(1400), wid)).unwrap().is_ordered_in());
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
    flush_with_stride(&mut server, presenting, wid, (100, 100), Stride(max.0 + 4));
    assert_eq!(
        server.window((Pid(1500), wid)).unwrap().backing_size(),
        sugarplum_models::PixelSize::default()
    );
    flush_with_stride(&mut server, presenting, wid, (100, 100), Stride(u32::MAX));
    assert_eq!(server.window((Pid(1500), wid)).unwrap().stride(), Stride(0));
    flush_with_stride(&mut server, presenting, wid, (100, 100), max);
    assert_eq!(server.window((Pid(1500), wid)).unwrap().stride(), max);
}

#[test]
fn the_presenter_goes_with_the_processs_last_connection() {
    // Before: the entry stayed after the process's connections were gone, so a later process with the same pid inherited it.
    let mut server = server();
    let (client, _) = shaped_client(&mut server, 1600, 100, 100);
    let second = connect(&mut server, 1600, "com.apple.calculator");
    let presenting = presenter(&mut server, 1600);
    assert!(server.is_presenter(presenting));
    let _ = server.disconnect(client);
    assert!(server.is_presenter(presenting), "one connection is left");
    let _ = server.disconnect(second);
    assert!(!server.is_presenter(presenting));
    // The same pid can present again for a new process that connects.
    let _ = connect(&mut server, 1600, "com.apple.calculator");
    let again = presenter(&mut server, 1600);
    assert!(server.is_presenter(again));
}

/// What the presenter connection was sent in `fx`, as the window ids of its `WindowGone` messages (and a marker for any
/// other message, so an unexpected delivery fails the comparison too).
fn gone_to(fx: &Outgoing, presenter: ConnectionId) -> Vec<Result<WindowId, String>> {
    presenter_deliveries(fx, presenter)
        .into_iter()
        .map(|message| match message {
            ServerMessage::WindowGone { wid } => Ok(*wid),
            other => Err(format!("{other:?}")),
        })
        .collect()
}

#[test]
fn a_released_window_is_told_to_its_presenter_and_its_file_discarded() {
    // Before: nothing told the presenter, and the file was only unmapped: the assertions on the presenter's deliveries and
    // on the `discard` entry failed.
    let mut server = server();
    let (client, wid) = shaped_client(&mut server, 1700, 100, 100);
    let (_, other) = shaped_client(&mut server, 1701, 100, 100);
    let presenting = presenter(&mut server, 1700);
    let bystander = presenter(&mut server, 1701);
    // The shapes unmapped the (empty) buffers; only what the release does is of interest.
    server.backings().0.borrow_mut().clear();
    let fx = release(&mut server, client, 1700, wid);
    assert_eq!(gone_to(&fx, presenting), [Ok(wid)]);
    assert!(
        gone_to(&fx, bystander).is_empty(),
        "another process's presenter is told nothing"
    );
    assert!(server.window((Pid(1700), wid)).is_none());
    assert_eq!(
        server.backings().0.borrow().as_slice(),
        [("discard", (Pid(1700), wid))]
    );
    // Releasing a window the server no longer has tells no one again.
    let fx = release(&mut server, client, 1700, wid);
    assert!(gone_to(&fx, presenting).is_empty());
    assert!(server.window((Pid(1701), other)).is_some());
}

#[test]
fn a_connection_going_away_tells_the_presenter_of_each_of_its_windows() {
    // Before: the presenter was sent nothing when a connection's windows were released at its disconnect.
    let mut server = server();
    let (first, first_window) = shaped_client(&mut server, 1710, 100, 100);
    let (second, second_window) = shaped_client(&mut server, 1710, 100, 100);
    let presenting = presenter(&mut server, 1710);
    server.backings().0.borrow_mut().clear();
    // The process still has a connection after the first goes: the presenter stays and hears of that window only.
    let fx = server.disconnect(first);
    assert_eq!(gone_to(&fx, presenting), [Ok(first_window)]);
    assert!(server.is_presenter(presenting));
    // With its last connection the presenter goes too, but it is told first.
    let fx = server.disconnect(second);
    assert_eq!(gone_to(&fx, presenting), [Ok(second_window)]);
    assert!(!server.is_presenter(presenting));
    assert_eq!(
        server.backings().0.borrow().as_slice(),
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
        generation: BufferGeneration(1),
        frame: FrameNumber(1),
    };
    let send_flush =
        |server: &mut WindowServer<NoPixels>, wid| server.handle(presenting, flush_message(wid));
    let unknown = WindowId(wid.0 + 90);
    assert_eq!(
        gone_to(&send_flush(&mut server, unknown), presenting),
        [Ok(unknown)]
    );
    // A window the app released is unknown from then on.
    let _ = release(&mut server, client, 1720, wid);
    assert_eq!(
        gone_to(&send_flush(&mut server, wid), presenting),
        [Ok(wid)]
    );
}

#[test]
fn a_refused_frame_is_not_answered() {
    let mut server = server();
    let (_, wid) = shaped_client(&mut server, 1730, 100, 100);
    let presenting = presenter(&mut server, 1730);
    let fx = server.handle(
        presenting,
        ClientMessage::Flush {
            wid,
            size: sugarplum_models::PixelSize::new(7, 7),
            stride: Stride(28),
            generation: BufferGeneration(1),
            frame: FrameNumber(1),
        },
    );
    assert!(presenter_deliveries(&fx, presenting).is_empty());
}
