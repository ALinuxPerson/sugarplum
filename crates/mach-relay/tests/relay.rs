//! The relay against a fake compositor and a real Mach client, offline and without Darling.
//!
//! This test has its own `main`: run normally it plays the relay and the compositor, registers a made-up
//! bootstrap name, and starts itself again with `--client NAME`, which plays an app. The client sends
//! (a) a request with a reply, (b) a `NewConnectionPort`-shaped complex request that carries a port, and
//! uses the connection port it gets back for (c) a request with and one without a reply port, (d) a
//! request with an out-of-line region, and (e) a request whose reply carries one, then (f) drops its send
//! right. The compositor checks what arrives and that the connection's socket closes.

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
    use std::process::{Command, ExitCode, Stdio};
    use std::sync::mpsc::{Sender, channel};
    use std::thread;
    use std::time::{Duration, Instant};

    use sugarplum_mach_relay::relay::{Config, Relay};
    use sugarplum_mig::handshake::{GetSessionPort, NewConnectionPort};
    use sugarplum_mig::message::{
        self, Bits, Descriptor, Disposition, Message, MessageBuilder, MessageError, MigError,
    };
    use sugarplum_mig::routine::RequestMessage;
    use sugarplum_models::paths::DarlingPath;
    use sugarplum_models::{MessageId, PortHandle, PortKind, Seq};
    use sugarplum_protocol::{
        ClientMessage, Encode, FRAME_LEN, FrameDecoder, Header, ServerMessage,
    };
    use sugarplum_sys::mach::{self as kernel, Mapping, PortName};

    const PING: MessageId = MessageId(29300);
    const SEND_REGION: MessageId = MessageId(29301);
    const GIVE_REGION: MessageId = MessageId(29302);
    /// The compositor makes a memory object on this connection and replies with a send right to it.
    const GIVE_MEMORY: MessageId = MessageId(29304);
    /// The compositor reads the object back through the relay, and tries reads and writes it must refuse.
    const CHECK_MEMORY: MessageId = MessageId(29305);
    /// A request with a zero-length out-of-line region, answered with a reply that carries one too.
    const EMPTY_REGION: MessageId = MessageId(29306);
    const MEMORY_A: &[u8] = b"memory pattern A";
    const MEMORY_B: &[u8] = b"client wrote B";
    const B_AT: usize = 16;

    /// The NDR record of a little-endian MIG message, which the replies of this test's own routines start with.
    const NDR: [u8; 8] = [0, 0, 0, 0, 1, 0, 0, 0];
    const REGION_LEN: usize = 200_000;
    /// `MACH_MSG_TYPE_MAKE_SEND_ONCE`, the disposition of a reply port a client makes for one request.
    const MAKE_SEND_ONCE: u32 = 21;
    const WAIT: Duration = Duration::from_secs(10);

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
    }

    fn serve(connection: usize, mut stream: UnixStream, events: Sender<Event>) {
        let mut decoder = FrameDecoder::default();
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let n = match stream.read(&mut buffer) {
                Ok(0) | Err(_) => {
                    let _ = events.send(Event::Closed(connection));
                    return;
                }
                Ok(n) => n,
            };
            decoder.push(&buffer[..n]);
            while let Ok(Some(packet)) = decoder.next_packet::<ClientMessage>() {
                let header = packet.frame.header();
                let Ok(ClientMessage::MachRequest { port, msgh_id, .. }) = packet.message else {
                    continue;
                };
                let _ = events.send(Event::Request {
                    connection,
                    kind: port,
                    id: msgh_id,
                    pid: header.pid.0,
                    token: header.seq.0,
                });
                let memory_ok = match msgh_id {
                    GIVE_MEMORY => {
                        let handle = memory_handle();
                        send(
                            &mut stream,
                            &ServerMessage::MachMemoryCreate { handle, size: 100 },
                            &[],
                        );
                        let write = ServerMessage::MachMemoryWrite {
                            handle,
                            offset: 0,
                            len: MEMORY_A.len() as u32,
                        };
                        send(&mut stream, &write, MEMORY_A);
                        true
                    }
                    CHECK_MEMORY => memory_checks(&mut stream, &mut decoder),
                    _ => true,
                };
                let reply = respond(connection, msgh_id, &packet.payload, memory_ok);
                if header.seq.0 == 0 {
                    continue;
                }
                let frame: [u8; FRAME_LEN] = ServerMessage::MachReply {
                    token: header.seq,
                    len: reply.len() as u32,
                }
                .encode(Header {
                    pid: header.pid,
                    seq: header.seq,
                })
                .into();
                if stream
                    .write_all(&frame)
                    .and_then(|()| stream.write_all(&reply))
                    .is_err()
                {
                    return;
                }
            }
        }
    }

    const fn memory_handle() -> PortHandle {
        PortHandle::memory(0).unwrap()
    }

    /// Write a frame and its payload to the relay.
    fn send(stream: &mut UnixStream, message: &ServerMessage, payload: &[u8]) {
        let frame: [u8; FRAME_LEN] = message.encode(Header::default()).into();
        stream.write_all(&frame).unwrap();
        stream.write_all(payload).unwrap();
    }

    /// Read `len` bytes at `offset` of the object through the relay: `None` if the relay refused.
    fn read_back(
        stream: &mut UnixStream,
        decoder: &mut FrameDecoder,
        handle: PortHandle,
        offset: u32,
        len: u32,
    ) -> Option<Vec<u8>> {
        let token = Seq(77);
        send(
            stream,
            &ServerMessage::MachMemoryRead {
                handle,
                offset,
                len,
                token,
            },
            &[],
        );
        let mut buffer = vec![0u8; 4096];
        loop {
            if let Ok(Some(packet)) = decoder.next_packet::<ClientMessage>() {
                if let Ok(ClientMessage::MachMemoryData { ok, .. }) = packet.message {
                    assert_eq!(packet.frame.header().seq, token);
                    return ok.then_some(packet.payload);
                }
                continue;
            }
            let n = stream.read(&mut buffer).unwrap();
            assert_ne!(n, 0, "the relay closed the socket during a memory read");
            decoder.push(&buffer[..n]);
        }
    }

    /// What the compositor expects of the relay's memory objects after the client wrote into its mapping.
    fn memory_checks(stream: &mut UnixStream, decoder: &mut FrameDecoder) -> bool {
        let handle = memory_handle();
        let wrote = read_back(stream, decoder, handle, B_AT as u32, MEMORY_B.len() as u32);
        let kept_a = read_back(stream, decoder, handle, 0, MEMORY_A.len() as u32);
        // Past the end, and an object nobody made: refused, with no bytes.
        let past_end = read_back(stream, decoder, handle, 1 << 20, 4);
        let unknown = read_back(stream, decoder, PortHandle::memory(9).unwrap(), 0, 4);
        // A write past the end changes nothing.
        let write = ServerMessage::MachMemoryWrite {
            handle,
            offset: 1 << 20,
            len: 4,
        };
        send(stream, &write, b"nope");
        let still_a = read_back(stream, decoder, handle, 0, MEMORY_A.len() as u32);
        wrote.as_deref() == Some(MEMORY_B)
            && kept_a.as_deref() == Some(MEMORY_A)
            && past_end.is_none()
            && unknown.is_none()
            && still_a.as_deref() == Some(MEMORY_A)
    }

    fn respond(connection: usize, id: MessageId, payload: &[u8], memory_ok: bool) -> Vec<u8> {
        let message = Message::parse(payload).expect("a whole message");
        let retcode = |code: u32, more: &[u8]| {
            let mut fields = code.to_le_bytes().to_vec();
            fields.extend_from_slice(more);
            MessageBuilder::reply_to(id).body(&ndr(&fields)).build()
        };
        match id {
            id if id == GetSessionPort::ID => MessageBuilder::reply_to(id)
                .port(PortHandle::SESSION, Disposition::MakeSend)
                .build(),
            id if id == NewConnectionPort::ID => {
                let ok = matches!(message.descriptors[..], [Descriptor::Port { handle, .. }] if handle != PortHandle::NULL);
                assert!(ok, "the event port must arrive as a handle");
                MessageBuilder::reply_to(id)
                    .port(PortHandle::CONNECTION, Disposition::MakeSend)
                    .body(&ndr(&(connection as u32 + 100).to_le_bytes()))
                    .build()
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
                .port(memory_handle(), Disposition::MoveSend)
                .body(&ndr(&0u32.to_le_bytes()))
                .build(),
            EMPTY_REGION => {
                let empty = matches!(message.descriptors[..], [Descriptor::Ool { size: 0, .. }]);
                MessageBuilder::reply_to(id)
                    .region(&[])
                    .body(&ndr(&u32::from(!empty).to_le_bytes()))
                    .build()
            }
            CHECK_MEMORY => retcode(u32::from(!memory_ok), &[]),
            _ => message::error_reply(id, MigError::BadId),
        }
    }

    fn compositor() -> Result<(), String> {
        let log =
            std::env::temp_dir().join(format!("sugarplum-relay-test-{}.log", std::process::id()));
        let _guard = sugarplum_logging::init(&log).map_err(|e| e.to_string())?;
        let name = format!("org.sugarplum.relay-test.{}", std::process::id());
        let socket =
            std::env::temp_dir().join(format!("sugarplum-relay-test-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).map_err(|e| e.to_string())?;
        let (events_out, events) = channel();
        thread::spawn(move || {
            for (connection, stream) in listener.incoming().enumerate() {
                let Ok(stream) = stream else { return };
                let events_out = events_out.clone();
                thread::spawn(move || serve(connection, stream, events_out));
            }
        });

        let service = kernel::allocate_receive().map_err(|e| e.to_string())?;
        kernel::insert_send_right(service).map_err(|e| e.to_string())?;
        kernel::bootstrap_register_service(&name, service).map_err(|e| e.to_string())?;
        let relay = Relay::new(
            Config {
                socket: DarlingPath::new(socket.clone()),
            },
            &[service],
        )
        .map_err(|e| e.to_string())?;
        let relay = std::sync::Arc::new(relay);
        let running = relay.clone();
        let relay_thread = thread::spawn(move || running.run());

        let mut child = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
            .args(["--client", &name])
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
            match events.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::Closed(connection)) => closed = Some(connection),
                Ok(event) => seen.push(event),
                Err(_) => {}
            }
        }
        relay.stop();
        relay_thread
            .join()
            .map_err(|_| "the relay panicked".to_owned())?
            .map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&socket);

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
                _ => None,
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

    // ---------------------------------------------------------------- the client process

    /// A raw message to `dest` with the reply port `reply`, with descriptors named by real ports and regions.
    fn raw(payload: &[u8], dest: PortName, reply: Option<PortName>) -> Vec<u8> {
        let mut message = message::decode_reply(
            payload,
            |handle, _| Ok(PortName(handle.0)),
            |bytes| kernel::make_region(bytes).map_err(|_| MessageError::Memory),
        )
        .expect("a buildable message");
        let complex = u32::from_le_bytes(message[..4].try_into().unwrap()) & Bits::COMPLEX.bits();
        let local = if reply.is_some() {
            MAKE_SEND_ONCE << 8
        } else {
            0
        };
        let bits = complex | u32::from(u8::from(Disposition::CopySend)) | local;
        message[..4].copy_from_slice(&bits.to_le_bytes());
        message[8..12].copy_from_slice(&dest.0.to_le_bytes());
        message[12..16].copy_from_slice(&reply.map_or(0, |port| port.0).to_le_bytes());
        message
    }

    struct Client {
        reply: PortName,
    }

    impl Client {
        /// Send a request and wait for its reply, parsed.
        fn call(&self, dest: PortName, payload: &[u8]) -> Result<Vec<u8>, String> {
            kernel::send(&raw(payload, dest, Some(self.reply)), WAIT).map_err(|e| e.to_string())?;
            let received = kernel::receive(self.reply, Some(WAIT)).map_err(|e| e.to_string())?;
            Ok(received.bytes)
        }
    }

    /// The NDR record followed by `fields`.
    fn ndr(fields: &[u8]) -> Vec<u8> {
        [&NDR[..], fields].concat()
    }

    const fn request(id: MessageId) -> MessageBuilder {
        MessageBuilder::request(id)
    }

    fn retcode(reply: &[u8], id: MessageId) -> Result<u32, String> {
        let message = Message::parse(reply).map_err(|e| e.to_string())?;
        if message.header.id != id.reply() {
            return Err(format!("reply id {} for request {id}", message.header.id));
        }
        message
            .body
            .get(8..12)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
            .ok_or_else(|| "short reply".into())
    }

    fn client(name: &str) -> Result<(), String> {
        let service = kernel::bootstrap_look_up_service(name).map_err(|e| e.to_string())?;
        let reply = kernel::allocate_receive().map_err(|e| e.to_string())?;
        let client = Client { reply };

        // (a) a simple request with a reply: the session port comes back as a port descriptor.
        let answer = client.call(service, &request(GetSessionPort::ID).build())?;
        let message = Message::parse(&answer).map_err(|e| e.to_string())?;
        let [
            Descriptor::Port {
                handle: PortHandle(session),
                ..
            },
        ] = message.descriptors[..]
        else {
            return Err(format!("GetSessionPort reply: {message:?}"));
        };
        println!("a: session port {session:#x}");

        // (b) a complex request that carries a port, answered with a connection port.
        let event = kernel::allocate_receive().map_err(|e| e.to_string())?;
        kernel::insert_send_right(event).map_err(|e| e.to_string())?;
        let bundle = b"org.sugarplum.relay-test\0";
        let mut fields = Vec::new();
        fields.extend_from_slice(&0u32.to_le_bytes());
        fields.extend_from_slice(&(bundle.len() as u32).to_le_bytes());
        fields.extend_from_slice(bundle);
        fields.resize(8 + bundle.len().next_multiple_of(4), 0);
        fields.extend_from_slice(&[0; 12]);
        let new = request(NewConnectionPort::ID)
            .port(PortHandle(event.0), Disposition::CopySend)
            .body(&ndr(&fields))
            .build();
        let answer = client.call(PortName(session), &new)?;
        let message = Message::parse(&answer).map_err(|e| e.to_string())?;
        let [
            Descriptor::Port {
                handle: PortHandle(connection),
                ..
            },
        ] = message.descriptors[..]
        else {
            return Err(format!("NewConnectionPort reply: {message:?}"));
        };
        let cid = u32::from_le_bytes(message.body[8..12].try_into().unwrap());
        println!("b: connection port {connection:#x}, cid {cid}");
        let connection = PortName(connection);

        // (c) a request on the connection port, with and without a reply port.
        let ping = request(PING).body(&ndr(&0xfeed_u32.to_le_bytes())).build();
        let answer = client.call(connection, &ping)?;
        let message = Message::parse(&answer).map_err(|e| e.to_string())?;
        if retcode(&answer, PING)? != 0 || message.body[12..16] != 0xfeed_u32.to_le_bytes() {
            return Err("the ping was not echoed".into());
        }
        kernel::send(&raw(&ping, connection, None), WAIT).map_err(|e| e.to_string())?;
        println!("c: ping answered, and one sent without a reply port");

        // (d) a request with an out-of-line region.
        let big = request(SEND_REGION)
            .region(&pattern(1))
            .body(&ndr(&[]))
            .build();
        let answer = client.call(connection, &big)?;
        if retcode(&answer, SEND_REGION)? != 0 {
            return Err("the compositor saw different bytes".into());
        }
        println!("d: {REGION_LEN} bytes arrived intact");

        // (e) a reply with an out-of-line region.
        let answer = client.call(connection, &request(GIVE_REGION).build())?;
        let message = Message::parse(&answer).map_err(|e| e.to_string())?;
        let [
            Descriptor::Ool {
                offset: address,
                size,
                ..
            },
        ] = message.descriptors[..]
        else {
            return Err(format!("GiveRegion reply: {message:?}"));
        };
        let bytes = kernel::take_region(address, size as usize).map_err(|e| e.to_string())?;
        if bytes != pattern(2) {
            return Err("the reply's region is damaged".into());
        }
        println!("e: {size} bytes came back intact");

        // (h) zero-length out-of-line regions, both ways: no allocation, address 0 (`mach_vm_allocate` of 0 fails).
        let empty = request(EMPTY_REGION).region(&[]).body(&ndr(&[])).build();
        let answer = client.call(connection, &empty)?;
        let message = Message::parse(&answer).map_err(|e| e.to_string())?;
        let [
            Descriptor::Ool {
                offset: 0, size: 0, ..
            },
        ] = message.descriptors[..]
        else {
            return Err(format!("EmptyRegion reply: {message:?}"));
        };
        if retcode(&answer, EMPTY_REGION)? != 0 {
            return Err("the compositor did not see an empty region".into());
        }
        println!("h: an empty out-of-line region went both ways");

        // (g) memory the relay owns: the compositor made it and wrote A; the client maps it, sees A, writes B,
        // and the compositor reads B back through the relay. Refused accesses are checked there too.
        let answer = client.call(connection, &request(GIVE_MEMORY).build())?;
        let message = Message::parse(&answer).map_err(|e| e.to_string())?;
        let [Descriptor::Port { handle: entry, .. }] = message.descriptors[..] else {
            return Err(format!("GiveMemory reply: {message:?}"));
        };
        let mapping = Mapping::map(PortName(entry.0), 4096, true).map_err(|e| e.to_string())?;
        if mapping.read(0, MEMORY_A.len()).map_err(|e| e.to_string())? != MEMORY_A {
            return Err("the client does not see the compositor's pattern".into());
        }
        mapping.write(B_AT, MEMORY_B).map_err(|e| e.to_string())?;
        let answer = client.call(connection, &request(CHECK_MEMORY).build())?;
        if retcode(&answer, CHECK_MEMORY)? != 0 {
            return Err("the compositor did not read the client's write back".into());
        }
        println!("g: shared memory both ways, and out-of-range accesses refused");

        // (f) drop the send right: the relay must close the connection's socket.
        kernel::deallocate(connection).map_err(|e| e.to_string())?;
        println!("f: dropped the connection port");
        println!("CLIENT PASS");
        Ok(())
    }
}
