//! The relay against a fake compositor and real Mach clients, offline and without Darling.
//!
//! This test has its own `main`: run normally it plays the relay and the compositor in one process, registers a made-up
//! bootstrap name, and starts itself again with `--client NAME`, which plays an app. The client sends
//! (a) a request with a reply, (b) a `NewConnectionPort`-shaped complex request that carries a port, and
//! uses the connection port it gets back for (c) a request with and one without a reply port, (d) a
//! request with an out-of-line region, and (e) a request whose reply carries one, then (f) drops its send
//! right. The compositor checks what arrives and that the connection's socket closes.
//!
//! Then the failure scenarios run in the same process as the relay, with a leak meter: the task's port names and
//! mapped regions are counted before and after many repetitions of each scenario (the relay's ports and the clients'
//! are all in this one task), and they must come back to where they were. The port names are judged in a native run only,
//! because under Rosetta some appear that are not the relay's.

#![forbid(unsafe_code)]

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    imp::main()
}

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod imp {
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::process::{Command, ExitCode, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use sugarplum_ipc::mach::{FrontAppOutcome, MAX_PAYLOAD_LEN};
    use sugarplum_ipc::{ClientMessage, MessageDecoder, ServerMessage, encode};
    use sugarplum_mach_relay::relay::{Config, Relay};
    use sugarplum_models::{
        MemoryAccess, MessageId, PortHandle, PortKind, ProcessSerialNumber, ReturnCode, Seq,
    };
    use sugarplum_paths::DarlingPath;
    use sugarplum_skylight_protocol_base::message::{
        self, Descriptor as WireDescriptor, Disposition, Message, MessageBuilder, MigError,
    };
    use sugarplum_skylight_protocol_base::routine::RequestMessage;
    use sugarplum_skylight_protocol_handshake::{GetSessionPort, NewConnectionPort};
    use sugarplum_sys::launch_services;
    use sugarplum_sys::mach::{
        self as kernel, Descriptor, Destination, Mapping, OutgoingMessage, ReceiveRight,
        ReceivedMessage, Semaphore, SendRight, is_translated, mapped_bytes, port_name_count,
    };

    const PING: MessageId = MessageId(29300);
    const SEND_REGION: MessageId = MessageId(29301);
    const GIVE_REGION: MessageId = MessageId(29302);
    /// The compositor makes a memory object on this connection and replies with a send right to it.
    const GIVE_MEMORY: MessageId = MessageId(29304);
    /// The compositor reads the object back through the relay, and tries reads and writes it must refuse.
    const CHECK_MEMORY: MessageId = MessageId(29305);
    /// A request with a zero-length out-of-line region, answered with a reply that carries one too.
    const EMPTY_REGION: MessageId = MessageId(29306);
    /// Never answered.
    const HANG: MessageId = MessageId(29310);
    /// Answered after a moment, from another thread.
    const DELAYED: MessageId = MessageId(29311);
    /// Carries a send right; answered with a status that does not name it.
    const KEEP_RIGHT: MessageId = MessageId(29312);
    /// Carries a send right; answered with a reply that names it twice.
    const NAME_TWICE: MessageId = MessageId(29313);
    /// Answered with bytes that are no message.
    const GARBAGE: MessageId = MessageId(29314);
    /// Answered with a reply that names a handle that was never made.
    const NAME_UNKNOWN: MessageId = MessageId(29315);
    /// The compositor makes a read-only (or read-write) memory object on the control socket and names it.
    const GIVE_MEMORY_RO: MessageId = MessageId(29316);
    const GIVE_MEMORY_RW: MessageId = MessageId(29317);
    /// Answered with a reply that names the right of the last `DELAYED` request that carried one.
    const NAME_OTHER: MessageId = MessageId(29318);
    /// The compositor wakes the connection's event port, eight times in a row.
    const WAKE_EVENT_PORT: MessageId = MessageId(29319);
    /// Carries a send-once right; the compositor keeps its handle.
    const KEEP_ONCE: MessageId = MessageId(29320);
    /// The compositor asks the relay for wakes it must refuse, on a connection socket: a handle that was never made, the
    /// null handle, one a pending request on the control socket holds, and a send-once right of this connection.
    const WAKE_REFUSED: MessageId = MessageId(29321);
    /// The compositor asks for a wake of this connection's event port on the control socket, which may not wake.
    const WAKE_ON_CONTROL: MessageId = MessageId(29322);
    /// One-way, carries a semaphore: the compositor has it signalled at once.
    const SIGNAL: MessageId = MessageId(29323);
    /// Carries a semaphore; the compositor keeps its handle.
    const KEEP_SEMAPHORE: MessageId = MessageId(29324);
    /// The compositor asks for a signal of the handle it kept, on the socket this request came on.
    const SIGNAL_KEPT: MessageId = MessageId(29325);
    /// The compositor asks for signals of the same handles as in `WAKE_REFUSED`.
    const SIGNAL_REFUSED: MessageId = MessageId(29326);
    /// The compositor asks for a signal of the connection's event port, which is no semaphore.
    const SIGNAL_EVENT_PORT: MessageId = MessageId(29327);
    const MEMORY_A: &[u8] = b"memory pattern A";
    const MEMORY_B: &[u8] = b"client wrote B";
    const B_AT: usize = 16;

    /// The NDR record of a little-endian MIG message, which the replies of this test's own routines start with.
    const NDR: [u8; 8] = [0, 0, 0, 0, 1, 0, 0, 0];
    const REGION_LEN: usize = 200_000;
    const WAIT: Duration = Duration::from_secs(10);
    /// How long a client waits for a reply that must come at once.
    const PROMPT: Duration = Duration::from_secs(3);
    /// What a scenario may leave in untagged memory: nothing like the regions it moves around.
    const MEMORY_SLACK: u64 = 256 * 1024;

    /// Bytes both sides can compute, so a region that arrives damaged is noticed.
    fn pattern(seed: u8) -> Vec<u8> {
        (0..REGION_LEN).map(|i| (i % 251) as u8 ^ seed).collect()
    }

    pub fn main() -> ExitCode {
        let mut args = std::env::args().skip(1);
        let result = match args.next().as_deref() {
            Some("--client") => client(&args.next().expect("a service name")),
            _ => compositor(),
        };
        match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("FAILED: {error}");
                ExitCode::FAILURE
            }
        }
    }

    // ---------------------------------------------------------------- the fake compositor

    #[derive(Debug)]
    enum Event {
        Request {
            connection: usize,
            kind: PortKind,
            id: MessageId,
            pid: u32,
            token: u32,
        },
        Closed(usize),
        /// The relay's answer to a front app report.
        FrontApp(Seq, FrontAppOutcome),
    }

    /// What the compositor counts for the scenarios.
    #[derive(Default)]
    struct Shared {
        accepts: AtomicUsize,
        closes: AtomicUsize,
        /// Every accepted stream, to cut them all at once.
        streams: Mutex<Vec<UnixStream>>,
        /// The next memory handle for the objects made on request.
        next_memory: AtomicU32,
        /// Delay the reply to `NewConnectionPort` by a moment.
        delay_new_connection: AtomicBool,
        /// The handle of the right the last `DELAYED` request carried.
        delayed_right: AtomicU32,
        /// The handle of the event port the last `NewConnectionPort` carried.
        event_handle: AtomicU32,
        /// The handle of the send-once right the last `KEEP_ONCE` carried.
        once_handle: AtomicU32,
        /// The handle of the semaphore the last `KEEP_SEMAPHORE` carried.
        semaphore_handle: AtomicU32,
    }

    impl Shared {
        /// Handles a connection may not name: one that was never made, the null handle, one a pending request on the
        /// control socket holds, and a send-once right.
        fn refused_handles(&self) -> [PortHandle; 4] {
            [
                PortHandle(0x3fff_fff0),
                PortHandle::NULL,
                PortHandle(self.delayed_right.load(Ordering::SeqCst)),
                PortHandle(self.once_handle.load(Ordering::SeqCst)),
            ]
        }

        /// Cut every connection the relay has to the compositor.
        fn cut_all(&self) {
            for stream in lock(&self.streams).drain(..) {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        }

        /// Send a message that is too long to be one on every connection, which the relay must then close itself.
        fn garble_all(&self) {
            for mut stream in lock(&self.streams).drain(..) {
                let _ = stream.write_all(&u32::MAX.to_le_bytes());
            }
        }
    }

    fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// How the compositor answers one request.
    enum Answer {
        Nothing,
        Now(Vec<u8>),
        Later(Vec<u8>, Duration),
    }

    fn serve(connection: usize, stream: UnixStream, events: Sender<Event>, shared: Arc<Shared>) {
        let writer = Arc::new(Mutex::new(stream.try_clone().unwrap()));
        let mut stream = stream;
        let mut decoder = MessageDecoder::default();
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let n = match stream.read(&mut buffer) {
                Ok(0) | Err(_) => {
                    shared.closes.fetch_add(1, Ordering::SeqCst);
                    let _ = events.send(Event::Closed(connection));
                    return;
                }
                Ok(n) => n,
            };
            decoder.push(&buffer[..n]);
            while let Some(message) = decoder.next_message().unwrap() {
                let (pid, token, port, msgh_id, payload) = match message {
                    ClientMessage::MachRequest {
                        pid,
                        token,
                        port,
                        msgh_id,
                        payload,
                    } => (pid, token, port, msgh_id, payload),
                    ClientMessage::MachFrontAppReported { token, outcome } => {
                        let _ = events.send(Event::FrontApp(token, outcome));
                        continue;
                    }
                    _ => continue,
                };
                let _ = events.send(Event::Request {
                    connection,
                    kind: port,
                    id: msgh_id,
                    pid: pid.0,
                    token: token.map_or(0, |token| token.0),
                });
                let mut memory_ok = true;
                match msgh_id {
                    GIVE_MEMORY => {
                        let handle = PortHandle::memory(0).unwrap();
                        let mut out = lock(&writer);
                        send(&mut out, &create(handle, MemoryAccess::ReadWrite));
                        let write = ServerMessage::MachMemoryWrite {
                            handle,
                            offset: 0,
                            bytes: MEMORY_A.to_vec(),
                        };
                        send(&mut out, &write);
                    }
                    CHECK_MEMORY => memory_ok = memory_checks(&mut stream, &writer, &mut decoder),
                    WAKE_EVENT_PORT | WAKE_ON_CONTROL => {
                        let port = PortHandle(shared.event_handle.load(Ordering::SeqCst));
                        let times = if msgh_id == WAKE_EVENT_PORT { 8 } else { 1 };
                        let mut out = lock(&writer);
                        for _ in 0..times {
                            send(&mut out, &ServerMessage::MachWake { port });
                        }
                    }
                    WAKE_REFUSED => {
                        let mut out = lock(&writer);
                        for port in shared.refused_handles() {
                            send(&mut out, &ServerMessage::MachWake { port });
                        }
                    }
                    SIGNAL => {
                        let request = Message::parse(&payload).expect("a whole message");
                        let [WireDescriptor::Port { handle: port, .. }] = request.descriptors[..]
                        else {
                            panic!("a signal request carries one port");
                        };
                        send(&mut lock(&writer), &ServerMessage::MachSignal { port });
                    }
                    SIGNAL_KEPT | SIGNAL_EVENT_PORT => {
                        let handle = if msgh_id == SIGNAL_KEPT {
                            &shared.semaphore_handle
                        } else {
                            &shared.event_handle
                        };
                        let port = PortHandle(handle.load(Ordering::SeqCst));
                        send(&mut lock(&writer), &ServerMessage::MachSignal { port });
                    }
                    SIGNAL_REFUSED => {
                        let mut out = lock(&writer);
                        for port in shared.refused_handles() {
                            send(&mut out, &ServerMessage::MachSignal { port });
                        }
                    }
                    _ => {}
                }
                let answer = respond(connection, msgh_id, &payload, memory_ok, &shared, &writer);
                let Some(token) = token else {
                    continue;
                };
                let deliver = {
                    let writer = writer.clone();
                    move |reply: Vec<u8>| {
                        let reply = ServerMessage::MachReply {
                            token,
                            payload: reply,
                        };
                        let _ = try_send(&mut lock(&writer), &reply);
                    }
                };
                match answer {
                    Answer::Nothing => {}
                    Answer::Now(reply) => deliver(reply),
                    Answer::Later(reply, delay) => {
                        thread::spawn(move || {
                            thread::sleep(delay);
                            deliver(reply);
                        });
                    }
                }
            }
        }
    }

    const fn create(handle: PortHandle, access: MemoryAccess) -> ServerMessage {
        ServerMessage::MachMemoryCreate {
            handle,
            size: 100,
            access,
        }
    }

    /// Write a message to the relay.
    fn try_send(stream: &mut UnixStream, message: &ServerMessage) -> std::io::Result<()> {
        let mut bytes = Vec::new();
        encode(message, &mut bytes);
        stream.write_all(&bytes)
    }

    fn send(stream: &mut UnixStream, message: &ServerMessage) {
        try_send(stream, message).unwrap();
    }

    /// Read `len` bytes at `offset` of the object through the relay: `None` if the relay refused.
    fn read_back(
        stream: &mut UnixStream,
        writer: &Mutex<UnixStream>,
        decoder: &mut MessageDecoder,
        handle: PortHandle,
        offset: u32,
        len: u32,
    ) -> Option<Vec<u8>> {
        let token = Seq(77);
        send(
            &mut lock(writer),
            &ServerMessage::MachMemoryRead {
                handle,
                offset,
                len,
                token,
            },
        );
        let mut buffer = vec![0u8; 4096];
        loop {
            if let Some(message) = decoder.next_message().unwrap() {
                if let ClientMessage::MachMemoryData {
                    token: answered,
                    bytes,
                } = message
                {
                    assert_eq!(answered, token);
                    return bytes;
                }
                continue;
            }
            let n = stream.read(&mut buffer).unwrap();
            assert_ne!(n, 0, "the relay closed the socket during a memory read");
            decoder.push(&buffer[..n]);
        }
    }

    /// What the compositor expects of the relay's memory objects after the client wrote into its mapping.
    fn memory_checks(
        stream: &mut UnixStream,
        writer: &Mutex<UnixStream>,
        decoder: &mut MessageDecoder,
    ) -> bool {
        let handle = PortHandle::memory(0).unwrap();
        let wrote = read_back(
            stream,
            writer,
            decoder,
            handle,
            B_AT as u32,
            MEMORY_B.len() as u32,
        );
        let kept_a = read_back(stream, writer, decoder, handle, 0, MEMORY_A.len() as u32);
        // Past the end, and an object nobody made: refused, with no bytes.
        let past_end = read_back(stream, writer, decoder, handle, 1 << 20, 4);
        let unknown = read_back(
            stream,
            writer,
            decoder,
            PortHandle::memory(9).unwrap(),
            0,
            4,
        );
        // A write past the end changes nothing.
        let write = ServerMessage::MachMemoryWrite {
            handle,
            offset: 1 << 20,
            bytes: b"nope".to_vec(),
        };
        send(&mut lock(writer), &write);
        let still_a = read_back(stream, writer, decoder, handle, 0, MEMORY_A.len() as u32);
        wrote.as_deref() == Some(MEMORY_B)
            && kept_a.as_deref() == Some(MEMORY_A)
            && past_end.is_none()
            && unknown.is_none()
            && still_a.as_deref() == Some(MEMORY_A)
    }

    fn respond(
        connection: usize,
        id: MessageId,
        payload: &[u8],
        memory_ok: bool,
        shared: &Shared,
        writer: &Mutex<UnixStream>,
    ) -> Answer {
        let message = Message::parse(payload).expect("a whole message");
        let retcode = |code: u32, more: &[u8]| {
            let mut fields = code.to_le_bytes().to_vec();
            fields.extend_from_slice(more);
            MessageBuilder::reply_to(id).body(&ndr(&fields)).build()
        };
        let right_handle = || match message.descriptors[..] {
            [WireDescriptor::Port { handle, .. }] => handle,
            _ => PortHandle::NULL,
        };
        Answer::Now(match id {
            id if id == GetSessionPort::ID => MessageBuilder::reply_to(id)
                .port(PortHandle::SESSION, Disposition::MakeSend)
                .build(),
            id if id == NewConnectionPort::ID => {
                let ok = matches!(message.descriptors[..], [WireDescriptor::Port { handle, .. }] if handle != PortHandle::NULL);
                assert!(ok, "the event port must arrive as a handle");
                shared
                    .event_handle
                    .store(right_handle().0, Ordering::SeqCst);
                let reply = MessageBuilder::reply_to(id)
                    .port(PortHandle::CONNECTION, Disposition::MakeSend)
                    .body(&ndr(&(connection as u32 + 100).to_le_bytes()))
                    .build();
                if shared.delay_new_connection.load(Ordering::SeqCst) {
                    return Answer::Later(reply, Duration::from_millis(60));
                }
                reply
            }
            PING => retcode(0, &message.body[8..12]),
            SEND_REGION => {
                let intact = message.region(0) == Some(&pattern(1)[..]);
                retcode(u32::from(!intact), &[])
            }
            GIVE_REGION => MessageBuilder::reply_to(id)
                .region(&pattern(2))
                .body(&ndr(&0u32.to_le_bytes()))
                .build(),
            GIVE_MEMORY => MessageBuilder::reply_to(id)
                .port(PortHandle::memory(0).unwrap(), Disposition::MoveSend)
                .body(&ndr(&0u32.to_le_bytes()))
                .build(),
            GIVE_MEMORY_RO | GIVE_MEMORY_RW => {
                let handle =
                    PortHandle::memory(shared.next_memory.fetch_add(1, Ordering::SeqCst)).unwrap();
                let access = if id == GIVE_MEMORY_RO {
                    MemoryAccess::ReadOnly
                } else {
                    MemoryAccess::ReadWrite
                };
                send(&mut lock(writer), &create(handle, access));
                MessageBuilder::reply_to(id)
                    .port(handle, Disposition::MoveSend)
                    .body(&ndr(&0u32.to_le_bytes()))
                    .build()
            }
            EMPTY_REGION => {
                let empty = matches!(
                    message.descriptors[..],
                    [WireDescriptor::Ool { size: 0, .. }]
                );
                MessageBuilder::reply_to(id)
                    .region(&[])
                    .body(&ndr(&u32::from(!empty).to_le_bytes()))
                    .build()
            }
            CHECK_MEMORY => retcode(u32::from(!memory_ok), &[]),
            HANG => return Answer::Nothing,
            DELAYED => {
                let handle = right_handle();
                if handle != PortHandle::NULL {
                    shared.delayed_right.store(handle.0, Ordering::SeqCst);
                }
                return Answer::Later(retcode(0, &[]), Duration::from_millis(25));
            }
            KEEP_RIGHT | WAKE_EVENT_PORT | WAKE_REFUSED | WAKE_ON_CONTROL | SIGNAL_KEPT
            | SIGNAL_REFUSED | SIGNAL_EVENT_PORT => retcode(0, &[]),
            // One-way: nothing is sent back.
            SIGNAL => return Answer::Nothing,
            KEEP_SEMAPHORE => {
                shared
                    .semaphore_handle
                    .store(right_handle().0, Ordering::SeqCst);
                retcode(0, &[])
            }
            KEEP_ONCE => {
                shared.once_handle.store(right_handle().0, Ordering::SeqCst);
                retcode(0, &[])
            }
            NAME_TWICE => {
                let handle = right_handle();
                MessageBuilder::reply_to(id)
                    .port(handle, Disposition::MoveSend)
                    .port(handle, Disposition::MoveSend)
                    .body(&ndr(&0u32.to_le_bytes()))
                    .build()
            }
            NAME_UNKNOWN => MessageBuilder::reply_to(id)
                .port(PortHandle(0x3fff_fff0), Disposition::MoveSend)
                .body(&ndr(&0u32.to_le_bytes()))
                .build(),
            NAME_OTHER => MessageBuilder::reply_to(id)
                .port(
                    PortHandle(shared.delayed_right.load(Ordering::SeqCst)),
                    Disposition::MoveSend,
                )
                .body(&ndr(&0u32.to_le_bytes()))
                .build(),
            GARBAGE => vec![1, 2, 3],
            _ => message::error_reply(id, MigError::BadId),
        })
    }

    /// A compositor listening on `socket`.
    struct Compositor {
        shared: Arc<Shared>,
        events: Receiver<Event>,
    }

    fn start_compositor(socket: &std::path::Path) -> Result<Compositor, String> {
        let _ = std::fs::remove_file(socket);
        let listener = UnixListener::bind(socket).map_err(|e| e.to_string())?;
        let (events_out, events) = channel();
        let shared = Arc::new(Shared::default());
        let accepting = shared.clone();
        thread::spawn(move || {
            for (connection, stream) in listener.incoming().enumerate() {
                let Ok(stream) = stream else { return };
                accepting.accepts.fetch_add(1, Ordering::SeqCst);
                lock(&accepting.streams).push(stream.try_clone().unwrap());
                let events_out = events_out.clone();
                let shared = accepting.clone();
                thread::spawn(move || serve(connection, stream, events_out, shared));
            }
        });
        Ok(Compositor { shared, events })
    }

    /// The NDR record followed by `fields`.
    fn ndr(fields: &[u8]) -> Vec<u8> {
        [&NDR[..], fields].concat()
    }

    const fn request(id: MessageId) -> MessageBuilder {
        MessageBuilder::request(id)
    }

    fn compositor() -> Result<(), String> {
        let log =
            std::env::temp_dir().join(format!("sugarplum-relay-test-{}.log", std::process::id()));
        let _guard = sugarplum_logging::init(&log).map_err(|e| e.to_string())?;
        let name = format!("org.sugarplum.relay-test.{}", std::process::id());
        // In `/tmp` whatever `TMPDIR` is: a socket's path is limited to about 100 bytes, and `TMPDIR` can be long.
        let socket = PathBuf::from(format!(
            "/tmp/sugarplum-relay-test-{}.sock",
            std::process::id()
        ));
        let compositor = start_compositor(&socket)?;

        let service = ReceiveRight::allocate().map_err(|e| e.to_string())?;
        let service_send = service.make_send().map_err(|e| e.to_string())?;
        kernel::bootstrap_register_service(&name, &service_send).map_err(|e| e.to_string())?;
        let mut config = Config::new(DarlingPath::new(socket.clone()));
        config.reconnect_delay = Duration::from_millis(20);
        // LaunchServices' part is played by `front_app_reports`: each call says what it was told and waits for its result.
        let (calls_out, calls) = channel();
        let (results, results_in) = channel();
        let tell = Box::new(move |psn| {
            let _ = calls_out.send(psn);
            results_in.recv().unwrap_or(Ok(ReturnCode::SUCCESS))
        });
        let relay = Relay::new(config, vec![service], tell).map_err(|e| e.to_string())?;
        let relay = Arc::new(relay);
        let running = relay.clone();
        let relay_thread = thread::spawn(move || running.run());

        let result = steps_of_an_app(&name, &compositor)
            .and_then(|()| front_app_reports(&name, &compositor, &calls, &results))
            .and_then(|()| scenarios(&name, &compositor, &relay_thread));
        relay.stop();
        let ran = relay_thread
            .join()
            .map_err(|_| "the relay panicked".to_owned())?
            .map_err(|e| e.to_string());
        let _ = std::fs::remove_file(&socket);
        result?;
        ran
    }

    /// The child process plays an app against the relay; the compositor checks what it saw.
    fn steps_of_an_app(name: &str, compositor: &Compositor) -> Result<(), String> {
        let mut child = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
            .args(["--client", name])
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let child_pid = child.id();
        let mut output = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut output)
            .map_err(|e| e.to_string())?;
        let status = child.wait().map_err(|e| e.to_string())?;
        print!("{output}");
        if !status.success() || !output.contains("CLIENT PASS") {
            return Err(format!("the client failed: {status}"));
        }

        // Collect what the compositor saw, until the connection's socket has closed.
        let mut seen = Vec::new();
        let deadline = Instant::now() + WAIT;
        let mut closed = None;
        while closed.is_none() && Instant::now() < deadline {
            match compositor.events.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::Closed(connection)) => closed = Some(connection),
                Ok(event) => seen.push(event),
                Err(_) => {}
            }
        }
        let requests: Vec<(usize, PortKind, MessageId, u32, u32)> = seen
            .iter()
            .filter_map(|event| match *event {
                Event::Request {
                    connection,
                    kind,
                    id,
                    pid,
                    token,
                } => Some((connection, kind, id, pid, token)),
                Event::Closed(_) | Event::FrontApp(..) => None,
            })
            .collect();
        let find = |id: MessageId| requests.iter().filter(|r| r.2 == id).collect::<Vec<_>>();
        let control = match find(GetSessionPort::ID)[..] {
            [&(control, PortKind::Service, _, pid, token)] if pid == child_pid && token != 0 => {
                control
            }
            ref other => return Err(format!("GetSessionPort: {other:?} in {seen:?}")),
        };
        let connection = match find(NewConnectionPort::ID)[..] {
            [&(connection, PortKind::Session, _, pid, token)] if pid == child_pid && token != 0 => {
                connection
            }
            ref other => return Err(format!("NewConnectionPort: {other:?}")),
        };
        if connection == control {
            return Err("NewConnectionPort used the control socket".into());
        }
        for id in [PING, SEND_REGION, GIVE_REGION] {
            let on_connection = requests
                .iter()
                .filter(|r| r.2 == id)
                .all(|r| r.0 == connection && r.1 == PortKind::Connection && r.3 == child_pid);
            if !on_connection || find(id).is_empty() {
                return Err(format!(
                    "routine {id} did not arrive on the connection socket: {:?}",
                    find(id)
                ));
            }
        }
        let tokens: Vec<u32> = find(PING).iter().map(|r| r.4).collect();
        if tokens.len() != 2 || tokens[0] == 0 || tokens[1] != 0 {
            return Err(format!(
                "expected a ping with a token and a ping without: {tokens:?}"
            ));
        }
        if closed != Some(connection) {
            return Err(format!(
                "the connection's socket did not close: closed={closed:?}"
            ));
        }
        println!(
            "COMPOSITOR PASS control={control} connection={connection} requests={}",
            requests.len()
        );
        Ok(())
    }

    // ---------------------------------------------------------------- clients

    /// A client of the relay in this process: the service it looked up and a port for replies.
    struct Client {
        service: SendRight,
        reply: ReceiveRight,
    }

    /// A request message built from mig bytes, addressed and with a reply port made from `reply` if there is one.
    fn outgoing(
        bytes: &[u8],
        dest: &SendRight,
        reply: Option<(&ReceiveRight, bool)>,
    ) -> OutgoingMessage {
        // A mig payload is the message and then the blob of its regions: the message is what is sent.
        let size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        let message = OutgoingMessage::from_bytes(&bytes[..size])
            .expect("a buildable message")
            .to(Destination::Send(dest));
        match reply {
            Some((port, once)) => message.reply_to(port, once),
            None => message,
        }
    }

    impl Client {
        fn new(name: &str) -> Result<Self, String> {
            Ok(Self {
                service: kernel::bootstrap_look_up_service(name).map_err(|e| e.to_string())?,
                reply: ReceiveRight::allocate().map_err(|e| e.to_string())?,
            })
        }

        /// Send a request to `dest` and wait for its reply.
        fn call(
            &self,
            dest: &SendRight,
            payload: &[u8],
            timeout: Duration,
        ) -> Result<ReceivedMessage, String> {
            outgoing(payload, dest, Some((&self.reply, true)))
                .send(WAIT)
                .map_err(|e| e.to_string())?;
            kernel::receive(&self.reply, Some(timeout)).map_err(|e| e.to_string())
        }
    }

    /// The status of a reply, or what was wrong with it.
    fn retcode(reply: &ReceivedMessage, id: MessageId) -> Result<i32, String> {
        let message = Message::parse(reply.bytes()).map_err(|e| e.to_string())?;
        if message.header.id != id.reply() {
            return Err(format!("reply id {} for request {id}", message.header.id));
        }
        message
            .body
            .get(8..12)
            .and_then(|b| b.try_into().ok())
            .map(i32::from_le_bytes)
            .ok_or_else(|| "short reply".into())
    }

    /// The session send right, from `GetSessionPort`.
    fn session_right(client: &Client) -> Result<SendRight, String> {
        let mut answer =
            client.call(&client.service, &request(GetSessionPort::ID).build(), WAIT)?;
        match answer.take_descriptor(0) {
            Ok(Descriptor::Send(right)) => Ok(right),
            other => Err(format!("GetSessionPort reply: {other:?}")),
        }
    }

    /// A `NewConnectionPort` request body that carries `event` as its port descriptor.
    fn new_connection_request() -> Vec<u8> {
        let bundle = b"org.sugarplum.relay-test\0";
        let mut fields = Vec::new();
        fields.extend_from_slice(&0u32.to_le_bytes());
        fields.extend_from_slice(&(bundle.len() as u32).to_le_bytes());
        fields.extend_from_slice(bundle);
        fields.resize(8 + bundle.len().next_multiple_of(4), 0);
        fields.extend_from_slice(&[0; 12]);
        request(NewConnectionPort::ID)
            .port(PortHandle(1), Disposition::CopySend)
            .body(&ndr(&fields))
            .build()
    }

    fn client(name: &str) -> Result<(), String> {
        let client = Client::new(name)?;

        // (a) a simple request with a reply: the session port comes back as a port descriptor.
        let session = session_right(&client)?;
        println!("a: session port {}", session.name());

        // (b) a complex request that carries a port, answered with a connection port.
        let event = ReceiveRight::allocate().map_err(|e| e.to_string())?;
        let event_send = event.make_send().map_err(|e| e.to_string())?;
        let mut new = outgoing(
            &new_connection_request(),
            &session,
            Some((&client.reply, true)),
        );
        new.copy_right(0, &event_send).map_err(|e| e.to_string())?;
        new.send(WAIT).map_err(|e| e.to_string())?;
        let mut answer = kernel::receive(&client.reply, Some(WAIT)).map_err(|e| e.to_string())?;
        let connection = match answer.take_descriptor(0) {
            Ok(Descriptor::Send(right)) => right,
            other => return Err(format!("NewConnectionPort reply: {other:?}")),
        };
        let cid = u32::from_le_bytes(
            Message::parse(answer.bytes())
                .map_err(|e| e.to_string())?
                .body[8..12]
                .try_into()
                .unwrap(),
        );
        println!("b: connection port {}, cid {cid}", connection.name());

        // (c) a request on the connection port, with and without a reply port.
        let ping = request(PING).body(&ndr(&0xfeed_u32.to_le_bytes())).build();
        let answer = client.call(&connection, &ping, WAIT)?;
        let parsed = Message::parse(answer.bytes()).map_err(|e| e.to_string())?;
        if retcode(&answer, PING)? != 0 || parsed.body[12..16] != 0xfeed_u32.to_le_bytes() {
            return Err("the ping was not echoed".into());
        }
        outgoing(&ping, &connection, None)
            .send(WAIT)
            .map_err(|e| e.to_string())?;
        println!("c: ping answered, and one sent without a reply port");

        // (d) a request with an out-of-line region.
        let big = request(SEND_REGION)
            .region(&pattern(1))
            .body(&ndr(&[]))
            .build();
        let mut message = outgoing(&big, &connection, Some((&client.reply, true)));
        message.region(0, &pattern(1)).map_err(|e| e.to_string())?;
        message.send(WAIT).map_err(|e| e.to_string())?;
        let answer = kernel::receive(&client.reply, Some(WAIT)).map_err(|e| e.to_string())?;
        if retcode(&answer, SEND_REGION)? != 0 {
            return Err("the compositor saw different bytes".into());
        }
        println!("d: {REGION_LEN} bytes arrived intact");

        // (e) a reply with an out-of-line region.
        let mut answer = client.call(&connection, &request(GIVE_REGION).build(), WAIT)?;
        let Ok(Descriptor::Region(region)) = answer.take_descriptor(0) else {
            return Err("the GiveRegion reply has no region".into());
        };
        if region.to_vec() != pattern(2) {
            return Err("the reply's region is damaged".into());
        }
        println!("e: {} bytes came back intact", region.len());

        // (h) zero-length out-of-line regions, both ways: no allocation, address 0 (`mach_vm_allocate` of 0 fails).
        let empty = request(EMPTY_REGION).region(&[]).body(&ndr(&[])).build();
        let mut message = outgoing(&empty, &connection, Some((&client.reply, true)));
        message.region(0, &[]).map_err(|e| e.to_string())?;
        message.send(WAIT).map_err(|e| e.to_string())?;
        let mut answer = kernel::receive(&client.reply, Some(WAIT)).map_err(|e| e.to_string())?;
        if !matches!(answer.take_descriptor(0), Ok(Descriptor::NoPort)) {
            return Err("the EmptyRegion reply carries a region".into());
        }
        if retcode(&answer, EMPTY_REGION)? != 0 {
            return Err("the compositor did not see an empty region".into());
        }
        println!("h: an empty out-of-line region went both ways");

        // (g) memory the relay owns: the compositor made it and wrote A; the client maps it, sees A, writes B, and the
        // compositor reads B back through the relay. Refused accesses are checked there too.
        let mut answer = client.call(&connection, &request(GIVE_MEMORY).build(), WAIT)?;
        let Ok(Descriptor::Send(entry)) = answer.take_descriptor(0) else {
            return Err("the GiveMemory reply has no entry".into());
        };
        let mut mapping = Mapping::map(&entry, 4096, true).map_err(|e| e.to_string())?;
        if mapping.read(0, MEMORY_A.len()).map_err(|e| e.to_string())? != MEMORY_A {
            return Err("the client does not see the compositor's pattern".into());
        }
        mapping.write(B_AT, MEMORY_B).map_err(|e| e.to_string())?;
        let answer = client.call(&connection, &request(CHECK_MEMORY).build(), WAIT)?;
        if retcode(&answer, CHECK_MEMORY)? != 0 {
            return Err("the compositor did not read the client's write back".into());
        }
        println!("g: shared memory both ways, and out-of-range accesses refused");

        // (f) drop the send right: the relay must close the connection's socket.
        drop(connection);
        println!("f: dropped the connection port");
        println!("CLIENT PASS");
        Ok(())
    }

    // ---------------------------------------------------------------- the front app

    /// The compositor reports the front app several times while LaunchServices is slow: the relay goes on serving, tells it
    /// of the newest app only, and answers every report.
    fn front_app_reports(
        name: &str,
        compositor: &Compositor,
        calls: &Receiver<ProcessSerialNumber>,
        results: &Sender<Result<ReturnCode, launch_services::Error>>,
    ) -> Result<(), String> {
        let client = Client::new(name)?;
        let psn = |low| ProcessSerialNumber { high: 0, low };
        // The relay opens its control socket first, at start.
        let report = |low, token| {
            let message = ServerMessage::MachFrontApp {
                psn: psn(low),
                token: Seq(token),
            };
            send(&mut lock(&compositor.shared.streams)[0], &message);
        };
        let called = |low| match calls.recv_timeout(PROMPT) {
            Ok(told) if told == psn(low) => Ok(()),
            other => Err(format!(
                "LaunchServices was told {other:?}, expected {:?}",
                psn(low)
            )),
        };
        let answered = |token, outcome| loop {
            match compositor.events.recv_timeout(PROMPT) {
                Ok(Event::FrontApp(got, what)) => {
                    let want = (Seq(token), outcome);
                    return if (got, what) == want {
                        Ok(())
                    } else {
                        Err(format!("answer {got:?} {what:?}, expected {want:?}"))
                    };
                }
                Ok(_) => {}
                Err(_) => return Err(format!("report {token} was not answered")),
            }
        };
        report(0x1001, 1);
        called(0x1001)?;
        report(0x2002, 2);
        report(0x3003, 3);
        report(0x4004, 4);
        // The first call has not returned. A request still gets its reply, which comes after the reports on the same socket.
        let ping = request(PING).body(&ndr(&1u32.to_le_bytes())).build();
        client
            .call(&client.service, &ping, PROMPT)
            .map_err(|e| format!("a request during a front app call: {e}"))?;
        let give = |result| results.send(result).map_err(|e| e.to_string());
        give(Ok(ReturnCode::SUCCESS))?;
        answered(1, FrontAppOutcome::Told(ReturnCode::SUCCESS))?;
        answered(2, FrontAppOutcome::Superseded)?;
        answered(3, FrontAppOutcome::Superseded)?;
        called(0x4004)?;
        give(Ok(ReturnCode::PROC_NOT_FOUND))?;
        answered(4, FrontAppOutcome::Told(ReturnCode::PROC_NOT_FOUND))?;
        report(0x5005, 5);
        called(0x5005)?;
        give(Err(launch_services::Error::NotLoaded(
            "this is a test".into(),
        )))?;
        answered(5, FrontAppOutcome::Unavailable)?;
        // Nothing but the newest of the three was passed on.
        if let Ok(more) = calls.try_recv() {
            return Err(format!("LaunchServices was told {more:?} too"));
        }
        println!("i: front app reports passed on in order, and all answered");
        Ok(())
    }

    // ---------------------------------------------------------------- the failure scenarios

    /// How many port names and untagged bytes the task has once the relay's threads have stopped changing them.
    fn settled() -> (usize, u64) {
        let mut last = (port_name_count().unwrap(), mapped_bytes());
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            thread::sleep(Duration::from_millis(60));
            let now = (port_name_count().unwrap(), mapped_bytes());
            if now == last || Instant::now() > deadline {
                return now;
            }
            last = now;
        }
    }

    /// Run `scenario` `reps` times and require that the port names and mapped memory are what they were before. One
    /// run first, for whatever the process keeps for good (threads, the first connection).
    ///
    /// The names do not count under Rosetta. Names that are not the relay's were seen to come there, and to stay for as long
    /// as they were watched, up to 12 seconds (SugarplumProject/sugarplum#126): an ended thread leaves a dead name
    /// until later threads are created, and one receive right appears that `sugarplum-sys` did not make, whose origin
    /// is not known. No native run had either.
    fn leak_meter(
        label: &str,
        reps: usize,
        compositor: &Compositor,
        mut scenario: impl FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        scenario().map_err(|e| format!("{label}: warm-up: {e}"))?;
        while compositor.events.try_recv().is_ok() {}
        let (names, memory) = settled();
        let started = Instant::now();
        for rep in 0..reps {
            scenario().map_err(|e| format!("{label}: repetition {rep}: {e}"))?;
            while compositor.events.try_recv().is_ok() {}
        }
        let (after_names, after_memory) = settled();
        println!(
            "LEAK {label}: {reps} repetitions in {:.1} s; port names {names} -> {after_names}, mapped bytes {memory} -> {after_memory}",
            started.elapsed().as_secs_f64()
        );
        // Fewer names than before is no leak: the baseline can hold a name that goes away later.
        if after_names > names && !is_translated() {
            return Err(format!(
                "{label}: {names} port names before and {after_names} after"
            ));
        }
        if after_memory > memory + MEMORY_SLACK {
            return Err(format!(
                "{label}: {memory} bytes mapped before and {after_memory} after"
            ));
        }
        Ok(())
    }

    /// Wait until `done` holds, at most `PROMPT`.
    fn eventually(what: &str, mut done: impl FnMut() -> bool) -> Result<(), String> {
        let deadline = Instant::now() + PROMPT;
        while !done() {
            if Instant::now() > deadline {
                return Err(format!("{what} did not happen in time"));
            }
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    /// A reply that is an error answering `id`.
    fn is_error_reply(reply: &ReceivedMessage, id: MessageId) -> Result<i32, String> {
        let code = retcode(reply, id)?;
        if code == 0 {
            return Err("an error was expected".into());
        }
        Ok(code)
    }

    fn scenarios(
        name: &str,
        compositor: &Compositor,
        relay: &thread::JoinHandle<Result<(), sugarplum_mach_relay::relay::Error>>,
    ) -> Result<(), String> {
        if is_translated() {
            println!("under Rosetta: port names are counted only in the native run");
        }
        let shared = &compositor.shared;
        let client = Client::new(name)?;
        let session = session_right(&client)?;
        let reps = 200;
        let alive = || {
            if relay.is_finished() {
                Err("the relay stopped".to_owned())
            } else {
                Ok(())
            }
        };

        // 1. A client dies with a request in flight: its reply port is gone when the compositor answers.
        let slow = 100;
        for (label, once) in [
            ("a client dies with a send-once reply right", true),
            ("a client dies with a send reply right", false),
        ] {
            leak_meter(label, slow, compositor, || {
                let port = ReceiveRight::allocate().map_err(|e| e.to_string())?;
                outgoing(
                    &request(DELAYED).build(),
                    &client.service,
                    Some((&port, once)),
                )
                .send(WAIT)
                .map_err(|e| e.to_string())?;
                drop(port);
                // The relay answers 25 ms later, to a port that is gone.
                thread::sleep(Duration::from_millis(40));
                alive()
            })?;
        }

        // 2. The compositor closes its sockets with requests pending, or sends what is no message: every call returns an
        // error at once, and the next call after the compositor is back succeeds.
        let ways: [(_, fn(&Shared)); 2] = [
            (
                "the compositor closes its sockets with requests pending",
                Shared::cut_all,
            ),
            (
                "the compositor sends what is no message with requests pending",
                Shared::garble_all,
            ),
        ];
        for (label, lose) in ways {
            leak_meter(label, slow, compositor, || {
                let calls: Vec<_> = (0..3)
                    .map(|_| {
                        let port = ReceiveRight::allocate().map_err(|e| e.to_string())?;
                        outgoing(&request(HANG).build(), &client.service, Some((&port, true)))
                            .send(WAIT)
                            .map_err(|e| e.to_string())?;
                        Ok::<_, String>(port)
                    })
                    .collect::<Result<_, _>>()?;
                thread::sleep(Duration::from_millis(15));
                lose(shared);
                let started = Instant::now();
                for port in &calls {
                    let reply = kernel::receive(port, Some(PROMPT))
                        .map_err(|e| format!("a call hung: {e}"))?;
                    let code = is_error_reply(&reply, HANG)?;
                    if code != i32::from(MigError::ServerDied) {
                        return Err(format!("expected MIG_SERVER_DIED, got {code}"));
                    }
                }
                if started.elapsed() > PROMPT {
                    return Err("the calls took too long to fail".into());
                }
                // The compositor is back (it accepts again) once the reconnect delay has passed.
                let mut last = Err("no call was made".to_owned());
                for _ in 0..40 {
                    thread::sleep(Duration::from_millis(10));
                    last = client
                        .call(
                            &client.service,
                            &request(GetSessionPort::ID).build(),
                            PROMPT,
                        )
                        .and_then(|reply| retcode_or_zero(&reply));
                    if last.is_ok() {
                        break;
                    }
                }
                last
            })?;
        }

        // 3. An oversized out-of-line region: the client gets an error and the control socket stays up.
        leak_meter("an oversized out-of-line region", 40, compositor, || {
            let big = request(SEND_REGION).region(&[]).body(&ndr(&[])).build();
            let mut message = outgoing(&big, &client.service, Some((&client.reply, true)));
            message
                .region(0, &vec![9; MAX_PAYLOAD_LEN + 1])
                .map_err(|e| e.to_string())?;
            message.send(WAIT).map_err(|e| e.to_string())?;
            let reply = kernel::receive(&client.reply, Some(PROMPT)).map_err(|e| e.to_string())?;
            let code = is_error_reply(&reply, SEND_REGION)?;
            if code != i32::from(MigError::BadArguments) {
                return Err(format!("expected MIG_BAD_ARGUMENTS, got {code}"));
            }
            // Another client's call still works.
            let other = Client::new(name)?;
            retcode_or_zero(&other.call(
                &other.service,
                &request(GetSessionPort::ID).build(),
                PROMPT,
            )?)
            .map(|_| ())
        })?;

        // 4. `NewConnectionPort` with no reply port opens no socket.
        let accepts = shared.accepts.load(Ordering::SeqCst);
        leak_meter(
            "NewConnectionPort without a reply port",
            reps,
            compositor,
            || {
                let event = ReceiveRight::allocate().map_err(|e| e.to_string())?;
                let mut message = outgoing(&new_connection_request(), &session, None);
                message
                    .move_right(0, event.make_send().map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
                message.send(WAIT).map_err(|e| e.to_string())?;
                // A call after it is answered, so the relay has handled the one before.
                client
                    .call(
                        &client.service,
                        &request(GetSessionPort::ID).build(),
                        PROMPT,
                    )
                    .map(|_| ())
            },
        )?;
        if shared.accepts.load(Ordering::SeqCst) != accepts {
            return Err("NewConnectionPort without a reply port opened a socket".into());
        }

        // 5. Descriptors the relay does not carry: out-of-line ports and a receive right.
        leak_meter("an out-of-line ports descriptor", reps, compositor, || {
            let other = ReceiveRight::allocate().map_err(|e| e.to_string())?;
            let send = other.make_send().map_err(|e| e.to_string())?;
            let bytes = unsupported_request(2);
            let mut message = outgoing(&bytes, &client.service, Some((&client.reply, true)));
            message.ool_ports(0, &[&send]).map_err(|e| e.to_string())?;
            message.send(WAIT).map_err(|e| e.to_string())?;
            let reply = kernel::receive(&client.reply, Some(PROMPT)).map_err(|e| e.to_string())?;
            is_error_reply(&reply, KEEP_RIGHT).map(|_| ())
        })?;
        leak_meter("a receive right", reps, compositor, || {
            let other = ReceiveRight::allocate().map_err(|e| e.to_string())?;
            let bytes = unsupported_request(0);
            let mut message = outgoing(&bytes, &client.service, Some((&client.reply, true)));
            message.move_receive(0, other).map_err(|e| e.to_string())?;
            message.send(WAIT).map_err(|e| e.to_string())?;
            let reply = kernel::receive(&client.reply, Some(PROMPT)).map_err(|e| e.to_string())?;
            is_error_reply(&reply, KEEP_RIGHT).map(|_| ())
        })?;

        // 6. The server's reply names a handle twice, names one that was never made, or does not decode.
        for (label, id) in [
            ("a reply that names a handle twice", NAME_TWICE),
            (
                "a reply that names a handle that does not exist",
                NAME_UNKNOWN,
            ),
            ("a reply that does not decode", GARBAGE),
        ] {
            leak_meter(label, reps, compositor, || {
                let other = ReceiveRight::allocate().map_err(|e| e.to_string())?;
                let bytes = request(id)
                    .port(PortHandle(1), Disposition::MoveSend)
                    .body(&ndr(&[]))
                    .build();
                let mut message = outgoing(&bytes, &session, Some((&client.reply, true)));
                message
                    .move_right(0, other.make_send().map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
                message.send(WAIT).map_err(|e| e.to_string())?;
                let reply =
                    kernel::receive(&client.reply, Some(PROMPT)).map_err(|e| e.to_string())?;
                let code = is_error_reply(&reply, id)?;
                if code != i32::from(MigError::ServerDied) {
                    return Err(format!("expected MIG_SERVER_DIED, got {code}"));
                }
                alive()
            })?;
        }

        // 6b. A reply that names the handle of another request, still waiting for its own reply, is refused, and that
        // request keeps its right until it is answered. Handle slots are reused, so ownership is what keeps them apart.
        leak_meter(
            "a reply that names another request's handle",
            reps,
            compositor,
            || {
                let held = ReceiveRight::allocate().map_err(|e| e.to_string())?;
                let waiting = ReceiveRight::allocate().map_err(|e| e.to_string())?;
                let bytes = request(DELAYED)
                    .port(PortHandle(1), Disposition::MoveSend)
                    .body(&ndr(&[]))
                    .build();
                let mut message = outgoing(&bytes, &session, Some((&waiting, true)));
                message
                    .move_right(0, held.make_send().map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
                message.send(WAIT).map_err(|e| e.to_string())?;
                // Let the relay forward it before the request that names its handle.
                thread::sleep(Duration::from_millis(5));
                let reply = client.call(
                    &client.service,
                    &request(NAME_OTHER).body(&ndr(&[])).build(),
                    PROMPT,
                )?;
                let code = is_error_reply(&reply, NAME_OTHER)?;
                if code != i32::from(MigError::ServerDied) {
                    return Err(format!("expected MIG_SERVER_DIED, got {code}"));
                }
                let reply = kernel::receive(&waiting, Some(PROMPT)).map_err(|e| e.to_string())?;
                if retcode(&reply, DELAYED)? != 0 {
                    return Err("the request whose handle was named failed".into());
                }
                alive()
            },
        )?;

        // 7. A client whose reply port queue is full does not delay another client's reply.
        leak_meter("a client with a full reply queue", 30, compositor, || {
            let stuck = ReceiveRight::allocate().map_err(|e| e.to_string())?;
            let ping = request(PING).body(&ndr(&1u32.to_le_bytes())).build();
            for _ in 0..8 {
                outgoing(&ping, &client.service, Some((&stuck, false)))
                    .send(WAIT)
                    .map_err(|e| e.to_string())?;
            }
            // The first replies fill the queue (five messages); the rest cannot be queued.
            thread::sleep(Duration::from_millis(100));
            let other = Client::new(name)?;
            let started = Instant::now();
            other.call(&other.service, &ping, PROMPT)?;
            let took = started.elapsed();
            if took > Duration::from_millis(100) {
                return Err(format!("another client waited {took:?}"));
            }
            Ok(())
        })?;

        // 8. A right sent on the session port is released when the reply is sent.
        leak_meter("a right sent on the session port", reps, compositor, || {
            let other = ReceiveRight::allocate().map_err(|e| e.to_string())?;
            let bytes = request(KEEP_RIGHT)
                .port(PortHandle(1), Disposition::MoveSend)
                .body(&ndr(&[]))
                .build();
            let mut message = outgoing(&bytes, &session, Some((&client.reply, true)));
            message
                .move_right(0, other.make_send().map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            message.send(WAIT).map_err(|e| e.to_string())?;
            let reply = kernel::receive(&client.reply, Some(PROMPT)).map_err(|e| e.to_string())?;
            if retcode(&reply, KEEP_RIGHT)? != 0 {
                return Err("the compositor refused".into());
            }
            Ok(())
        })?;

        // 9. The reply that creates a connection cannot be delivered: the connection is gone afterwards.
        shared.delay_new_connection.store(true, Ordering::SeqCst);
        for (label, once) in [
            ("an undeliverable connection reply, send-once", true),
            ("an undeliverable connection reply, send", false),
        ] {
            let (accepts, closes) = (
                shared.accepts.load(Ordering::SeqCst),
                shared.closes.load(Ordering::SeqCst),
            );
            let mut reps_run = 0usize;
            leak_meter(label, 40, compositor, || {
                reps_run += 1;
                let (accepted, closed) = (
                    shared.accepts.load(Ordering::SeqCst),
                    shared.closes.load(Ordering::SeqCst),
                );
                let port = ReceiveRight::allocate().map_err(|e| e.to_string())?;
                let event = ReceiveRight::allocate().map_err(|e| e.to_string())?;
                let mut message =
                    outgoing(&new_connection_request(), &session, Some((&port, once)));
                message
                    .move_right(0, event.make_send().map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
                message.send(WAIT).map_err(|e| e.to_string())?;
                // The client goes away once the relay has opened the connection and before the compositor answers.
                eventually("the compositor accepting the connection", || {
                    shared.accepts.load(Ordering::SeqCst) > accepted
                })?;
                drop(port);
                eventually("the connection's socket closing", || {
                    shared.closes.load(Ordering::SeqCst) > closed
                })
            })?;
            if shared.accepts.load(Ordering::SeqCst) - accepts != reps_run
                || shared.closes.load(Ordering::SeqCst) - closes != reps_run
            {
                return Err(format!(
                    "{label}: every connection that was opened must have been closed"
                ));
            }
        }
        shared.delay_new_connection.store(false, Ordering::SeqCst);

        // 10. A read-only memory object cannot be mapped writable by the client; a read-write one can.
        for _ in 0..5 {
            let mut answer =
                client.call(&client.service, &request(GIVE_MEMORY_RO).build(), PROMPT)?;
            let Ok(Descriptor::Send(read_only)) = answer.take_descriptor(0) else {
                return Err("no entry for the read-only object".into());
            };
            if Mapping::map(&read_only, 4096, true).is_ok() {
                return Err("a read-only object was mapped writable".into());
            }
            Mapping::map(&read_only, 4096, false)
                .map_err(|e| format!("a read-only object cannot be mapped read-only: {e}"))?;
            let mut answer =
                client.call(&client.service, &request(GIVE_MEMORY_RW).build(), PROMPT)?;
            let Ok(Descriptor::Send(read_write)) = answer.take_descriptor(0) else {
                return Err("no entry for the read-write object".into());
            };
            Mapping::map(&read_write, 4096, true)
                .map_err(|e| format!("a read-write object cannot be mapped writable: {e}"))?;
        }
        wakes(name, &alive)?;
        signals(name, compositor, &alive)?;
        println!("SCENARIOS PASS");
        Ok(())
    }

    /// How many messages are queued on `port`, waiting a moment for them.
    fn queued(port: &ReceiveRight) -> Vec<ReceivedMessage> {
        let mut found = Vec::new();
        while let Ok(message) = kernel::receive(port, Some(Duration::from_millis(100))) {
            found.push(message);
        }
        found
    }

    /// Open a connection whose event port is `event`, and return the send right to its port.
    fn open_connection(
        client: &Client,
        session: &SendRight,
        event: &ReceiveRight,
    ) -> Result<SendRight, String> {
        let event_send = event.make_send().map_err(|e| e.to_string())?;
        let mut new = outgoing(
            &new_connection_request(),
            session,
            Some((&client.reply, true)),
        );
        new.copy_right(0, &event_send).map_err(|e| e.to_string())?;
        new.send(WAIT).map_err(|e| e.to_string())?;
        let mut answer = kernel::receive(&client.reply, Some(WAIT)).map_err(|e| e.to_string())?;
        match answer.take_descriptor(0) {
            Ok(Descriptor::Send(right)) => Ok(right),
            other => Err(format!("no connection port: {other:?}")),
        }
    }

    /// Check that a reply to `id` has status 0.
    fn ok(reply: &ReceivedMessage, id: MessageId) -> Result<(), String> {
        match retcode(reply, id)? {
            0 => Ok(()),
            code => Err(format!("status {code}")),
        }
    }

    /// Scenario 11, `MachWake`: the compositor wakes a client's event port through the relay. The bare id-0 message arrives, and a
    /// full queue and a dead port are not errors. A handle that is not a send right of this connection (unknown, null,
    /// another request's, a send-once right) and any wake on the control socket are refused and deliver nothing.
    fn wakes(name: &str, alive: &impl Fn() -> Result<(), String>) -> Result<(), String> {
        let client = Client::new(name)?;
        let session = session_right(&client)?;
        let event = ReceiveRight::allocate().map_err(|e| e.to_string())?;
        let connection = open_connection(&client, &session, &event)?;

        // Eight wakes: the queue holds fewer, the relay does not wait for room, and a bare id-0 message arrives.
        let wake = request(WAKE_EVENT_PORT).body(&ndr(&[])).build();
        ok(&client.call(&connection, &wake, PROMPT)?, WAKE_EVENT_PORT)?;
        let arrived = queued(&event);
        if arrived.is_empty() || arrived.len() > 8 {
            return Err(format!("{} wakes arrived for 8 sent", arrived.len()));
        }
        if arrived
            .iter()
            .any(|m| m.id() != MessageId(0) || m.size() != 24)
        {
            return Err("a wake is not the bare 24-byte id-0 message".into());
        }
        println!(
            "11: {} of 8 wakes arrived, the rest found the queue full",
            arrived.len()
        );

        // A send-once right of this connection, a right a request on the control socket holds, and the refusals.
        let once_port = ReceiveRight::allocate().map_err(|e| e.to_string())?;
        let keep = request(KEEP_ONCE)
            .port(PortHandle(1), Disposition::MakeSendOnce)
            .body(&ndr(&[]))
            .build();
        let mut message = outgoing(&keep, &connection, Some((&client.reply, true)));
        message
            .make_send_once(0, &once_port)
            .map_err(|e| e.to_string())?;
        message.send(WAIT).map_err(|e| e.to_string())?;
        let reply = kernel::receive(&client.reply, Some(PROMPT)).map_err(|e| e.to_string())?;
        ok(&reply, KEEP_ONCE)?;
        let held = ReceiveRight::allocate().map_err(|e| e.to_string())?;
        let waiting = ReceiveRight::allocate().map_err(|e| e.to_string())?;
        let pending = request(DELAYED)
            .port(PortHandle(1), Disposition::MoveSend)
            .body(&ndr(&[]))
            .build();
        let mut message = outgoing(&pending, &session, Some((&waiting, true)));
        message
            .move_right(0, held.make_send().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        message.send(WAIT).map_err(|e| e.to_string())?;
        thread::sleep(Duration::from_millis(5));
        let refused = request(WAKE_REFUSED).body(&ndr(&[])).build();
        ok(&client.call(&connection, &refused, PROMPT)?, WAKE_REFUSED)?;
        let on_control = request(WAKE_ON_CONTROL).body(&ndr(&[])).build();
        ok(
            &client.call(&client.service, &on_control, PROMPT)?,
            WAKE_ON_CONTROL,
        )?;
        for (label, port) in [
            ("the event port", &event),
            ("the send right of a pending request", &held),
            ("the send-once right", &once_port),
        ] {
            let stray = queued(port);
            if !stray.is_empty() {
                return Err(format!(
                    "a refused wake reached {label}: {} message(s)",
                    stray.len()
                ));
            }
        }
        ok(
            &kernel::receive(&waiting, Some(PROMPT)).map_err(|e| e.to_string())?,
            DELAYED,
        )?;
        // The refusals changed nothing: the event port still wakes.
        ok(&client.call(&connection, &wake, PROMPT)?, WAKE_EVENT_PORT)?;
        if queued(&event).is_empty() {
            return Err("the event port stopped waking after refusals".into());
        }
        println!(
            "11: wakes of unknown, null, foreign and send-once handles and on the control socket were refused"
        );

        // A client that went away: its event port is dead, which is not an error, and the relay goes on.
        drop(event);
        ok(&client.call(&connection, &wake, PROMPT)?, WAKE_EVENT_PORT)?;
        alive()?;
        println!("11: a wake of a dead port was ignored");
        Ok(())
    }

    /// Scenario 12, `MachSignal`: a client blocks on a semaphore it sent in a one-way request, as `SLSReenableUpdate` does,
    /// and the compositor has the relay signal it. Each signal uses the right up. What a connection may not name is
    /// refused and changes nothing, and a semaphore that is gone does no harm.
    fn signals(
        name: &str,
        compositor: &Compositor,
        alive: &impl Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        let client = Client::new(name)?;
        let session = session_right(&client)?;
        let event = ReceiveRight::allocate().map_err(|e| e.to_string())?;
        let connection = open_connection(&client, &session, &event)?;
        let other_event = ReceiveRight::allocate().map_err(|e| e.to_string())?;
        let other = open_connection(&client, &session, &other_event)?;
        // A request on the connection that carries the semaphore's right.
        let carrying = |id, semaphore: &Semaphore, reply| {
            let bytes = request(id)
                .port(PortHandle(1), Disposition::MoveSend)
                .body(&ndr(&[]))
                .build();
            let mut message = outgoing(&bytes, &connection, reply);
            message
                .copy_right(0, semaphore.right())
                .and_then(|()| message.send(WAIT))
                .map_err(|e| e.to_string())
        };
        let keep = |semaphore: &Semaphore| {
            carrying(KEEP_SEMAPHORE, semaphore, Some((&client.reply, true)))?;
            let reply = kernel::receive(&client.reply, Some(PROMPT)).map_err(|e| e.to_string())?;
            ok(&reply, KEEP_SEMAPHORE)
        };
        let ask = |dest: &SendRight, id| {
            let bytes = request(id).body(&ndr(&[])).build();
            ok(&client.call(dest, &bytes, PROMPT)?, id)
        };
        let signalled = |semaphore: &Semaphore, what: &str| {
            let started = Instant::now();
            semaphore
                .wait(WAIT)
                .map_err(|e| format!("{what}: no signal: {e}"))?;
            let took = started.elapsed();
            if took > Duration::from_millis(500) {
                return Err(format!("{what}: the signal took {took:?}"));
            }
            Ok(())
        };
        let silent =
            |semaphore: &Semaphore, what: &str| match semaphore.wait(Duration::from_millis(50)) {
                Err(kernel::MachError::TimedOut) => Ok(()),
                other => Err(format!("{what}: {other:?} instead of no signal")),
            };

        leak_meter("a semaphore signalled", 200, compositor, || {
            let semaphore = Semaphore::new().map_err(|e| e.to_string())?;
            carrying(SIGNAL, &semaphore, None)?;
            signalled(&semaphore, "a one-way request")
        })?;
        leak_meter(
            "a semaphore destroyed before its signal",
            200,
            compositor,
            || {
                let semaphore = Semaphore::new().map_err(|e| e.to_string())?;
                keep(&semaphore)?;
                drop(semaphore);
                ask(&connection, SIGNAL_KEPT)?;
                alive()
            },
        )?;

        // Another connection and the control socket cannot use the handle, and leave it as it was.
        let semaphore = Semaphore::new().map_err(|e| e.to_string())?;
        keep(&semaphore)?;
        ask(&other, SIGNAL_KEPT)?;
        silent(&semaphore, "a signal on another connection")?;
        ask(&client.service, SIGNAL_KEPT)?;
        silent(&semaphore, "a signal on the control socket")?;
        ask(&connection, SIGNAL_KEPT)?;
        signalled(&semaphore, "the connection's own signal")?;
        // The right is used up: the same handle does nothing any more.
        ask(&connection, SIGNAL_KEPT)?;
        silent(&semaphore, "a second signal")?;
        println!("12: a semaphore is signalled once, and only for its own connection");

        // Handles that are no send right of this connection, one of them held by a request that still waits.
        let once_port = ReceiveRight::allocate().map_err(|e| e.to_string())?;
        let bytes = request(KEEP_ONCE)
            .port(PortHandle(1), Disposition::MakeSendOnce)
            .body(&ndr(&[]))
            .build();
        let mut message = outgoing(&bytes, &connection, Some((&client.reply, true)));
        message
            .make_send_once(0, &once_port)
            .and_then(|()| message.send(WAIT))
            .map_err(|e| e.to_string())?;
        let reply = kernel::receive(&client.reply, Some(PROMPT)).map_err(|e| e.to_string())?;
        ok(&reply, KEEP_ONCE)?;
        let waiting = ReceiveRight::allocate().map_err(|e| e.to_string())?;
        let bytes = request(DELAYED)
            .port(PortHandle(1), Disposition::MoveSend)
            .body(&ndr(&[]))
            .build();
        let mut message = outgoing(&bytes, &session, Some((&waiting, true)));
        message
            .copy_right(0, semaphore.right())
            .and_then(|()| message.send(WAIT))
            .map_err(|e| e.to_string())?;
        thread::sleep(Duration::from_millis(5));
        ask(&connection, SIGNAL_REFUSED)?;
        silent(&semaphore, "a signal of a pending request's right")?;
        if !queued(&once_port).is_empty() {
            return Err("a refused signal used or released the send-once right".into());
        }
        let reply = kernel::receive(&waiting, Some(PROMPT)).map_err(|e| e.to_string())?;
        ok(&reply, DELAYED)?;
        println!("12: signals of unknown, null, foreign and send-once handles were refused");

        // The event port of the newest connection is a send right of it, but no semaphore: the signal fails and the
        // right is given up, so that connection is not woken again. Nothing else is touched.
        ask(&other, WAKE_EVENT_PORT)?;
        if queued(&other_event).is_empty() {
            return Err("the event port was not woken".into());
        }
        ask(&other, SIGNAL_EVENT_PORT)?;
        ask(&other, WAKE_EVENT_PORT)?;
        if !queued(&other_event).is_empty() {
            return Err("an event port whose right was given up was reached".into());
        }
        carrying(SIGNAL, &semaphore, None)?;
        signalled(&semaphore, "a request after the refusals")?;
        println!("12: a signal of a port that is no semaphore costs that right only");
        alive()
    }

    /// A request with one descriptor of the given kind (0 port, 2 out-of-line ports), for the relay to refuse.
    fn unsupported_request(kind: u8) -> Vec<u8> {
        let mut bytes = request(KEEP_RIGHT)
            .port(PortHandle(1), Disposition::MoveSend)
            .body(&ndr(&[]))
            .build();
        // The port descriptor is 12 bytes; the out-of-line ports descriptor is 16: rebuild with the right layout.
        if kind == 2 {
            let mut body = ndr(&[]);
            let mut descriptor = [0u8; 16];
            descriptor[11] = 2;
            let mut message = vec![0u8; 24];
            message[..4].copy_from_slice(&0x8000_0000u32.to_le_bytes());
            message[20..24].copy_from_slice(&KEEP_RIGHT.0.to_le_bytes());
            message.extend_from_slice(&1u32.to_le_bytes());
            message.extend_from_slice(&descriptor);
            message.append(&mut body);
            let size = message.len() as u32;
            message[4..8].copy_from_slice(&size.to_le_bytes());
            bytes = message;
        }
        bytes
    }

    fn retcode_or_zero(reply: &ReceivedMessage) -> Result<(), String> {
        let message = Message::parse(reply.bytes()).map_err(|e| e.to_string())?;
        // A reply that returns values has no status word; a 36-byte one is a status.
        if message.header.size == 36 {
            let code = i32::from_le_bytes(message.body[8..12].try_into().unwrap());
            if code != 0 {
                return Err(format!("status {code}"));
            }
        }
        Ok(())
    }
}
