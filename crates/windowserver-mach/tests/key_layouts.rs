//! Compares [`sugarplum_windowserver_mach::uchr`] with the Mac's own `UCKeyTranslate` over every keyboard layout macOS has,
//! and replays the key events Big Sur's WindowServer was recorded sending.
//!
//! The layouts are read from the Mac that runs the test, because they are Apple's. The test has its own `main`: Text Input
//! Sources only works on the main thread.

#[cfg(target_os = "macos")]
fn main() {
    imp::main();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("key_layouts: nothing to compare with: UCKeyTranslate is only on macOS");
}

#[cfg(target_os = "macos")]
mod imp {
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::Instant;

    use evdev::KeyCode;
    use sugarplum_mig::connection::{GetPortStreamOutofline, SessionUser, SetKeyTranslationTable};
    use sugarplum_mig::event_stream::{EventRecord, StreamRecord, field};
    use sugarplum_mig::handshake::{ClientFlags, NewConnectionPort};
    use sugarplum_mig::message::Message;
    use sugarplum_mig::routine::RequestMessage;
    use sugarplum_mig::session::{CreateApplication, SetFrontProcess, Word};
    use sugarplum_models::{
        ConnectionId, DesktopSize, DisplayScale, EvdevCode, HostTime, Key, KeyAction, KeyboardType,
        Pid, PixelSize, PortHandle, PortKind, ProcessSerialNumber, Seq, VirtualKeycode,
    };
    use sugarplum_protocol::{ClientMessage, Header, ServerMessage};
    use sugarplum_sys::hitoolbox::{InputSource, Layout as HostLayout, Translation};
    use sugarplum_windowserver_base::{Backings, Config, Input, WindowKey};
    use sugarplum_windowserver_mach::MachWindowServer;
    use sugarplum_windowserver_mach::uchr::{
        CarbonModifiers, DeadKeyState, Keystroke, Layout, TranslateError,
    };

    const RECORDED: &str = include_str!("../../mig/src/recorded/event-streams-paired-3.txt");
    const US: &str = "com.apple.keylayout.US";
    const GERMAN: &str = "com.apple.keylayout.German";
    /// macOS 27.2 has 262. Far fewer would mean that the list is not the installed layouts.
    const LEAST_LAYOUTS: usize = 150;

    const ACTIONS: [KeyAction; 3] = [KeyAction::Down, KeyAction::Up, KeyAction::AutoRepeat];
    const ANSI: KeyboardType = KeyboardType(40);
    /// ISO, JIS, the reference VM's posted events, two numbers just outside Apple's range, and one of no keyboard.
    const OTHER_KEYBOARDS: [KeyboardType; 6] = [
        KeyboardType(41),
        KeyboardType(42),
        KeyboardType(46),
        KeyboardType(30),
        KeyboardType(194),
        KeyboardType(60_000),
    ];
    const KEYS: std::ops::Range<u16> = 0..128;

    /// Both sides of the comparison for one layout.
    struct Pair {
        id: String,
        host: HostLayout,
        ours: Layout,
        compared: u64,
        /// The translations that a mistake in the layout made fail.
        damaged: u64,
    }

    impl Pair {
        /// Translate on both sides, demand the same answer and return the dead-key state after it.
        fn compare<const ROOM: usize>(
            &mut self,
            key: Keystroke,
            state: DeadKeyState,
        ) -> DeadKeyState {
            let request = Translation {
                code: key.code,
                action: key.action,
                modifiers: key.modifiers.bits().into(),
                keyboard_type: key.keyboard_type,
                no_dead_keys: !key.dead_keys,
            };
            let mut host_state = state.0;
            let mut host_text = [0; ROOM];
            let host = self
                .host
                .translate(request, &mut host_state, &mut host_text)
                .unwrap();
            let mut our_state = state;
            let mut our_text = [0; ROOM];
            let ours = match self.ours.translate(key, &mut our_state, &mut our_text) {
                Ok(length) => Some(length),
                Err(TranslateError::BufferTooSmall) => None,
                Err(TranslateError::Layout(_)) => {
                    self.damaged += 1;
                    None
                }
            };
            self.compared += 1;
            assert_eq!(
                (ours, our_text),
                (host, host_text),
                "{}: the text of {key:?} from {state:?} (left: ours, right: the Mac's)",
                self.id
            );
            // On an error the Mac's state is of no use, and ours stays.
            let expected = if host.is_some() { host_state } else { state.0 };
            assert_eq!(
                our_state.0, expected,
                "{}: the state after {key:?} from {state:?} (left: ours, right: the Mac's)",
                self.id
            );
            our_state
        }

        /// Every key with every modifier state from no dead key, on several keyboards. Returns the states that leaves.
        fn compare_all_keys(&mut self) -> BTreeSet<DeadKeyState> {
            let mut left = BTreeSet::new();
            for code in KEYS.map(VirtualKeycode) {
                for modifiers in (0..32).map(CarbonModifiers::from_bits_retain) {
                    let stroke = |action, keyboard_type, dead_keys| Keystroke {
                        code,
                        action,
                        modifiers,
                        keyboard_type,
                        dead_keys,
                    };
                    let none = DeadKeyState::default();
                    for action in ACTIONS {
                        left.insert(self.compare::<20>(stroke(action, ANSI, true), none));
                        self.compare::<20>(stroke(action, ANSI, false), none);
                    }
                    // The server asks for one unit at a time too.
                    self.compare::<1>(stroke(KeyAction::Down, ANSI, false), none);
                    for keyboard in OTHER_KEYBOARDS {
                        self.compare::<20>(stroke(KeyAction::Down, keyboard, true), none);
                    }
                }
            }
            left.remove(&DeadKeyState::default());
            left
        }

        /// Every key after every dead key, and after what that leaves in turn, until nothing new comes up. Returns how
        /// many states there were.
        fn compare_dead_keys(&mut self, mut waiting: BTreeSet<DeadKeyState>) -> usize {
            let mut seen = waiting.clone();
            while let Some(state) = waiting.pop_first() {
                for code in KEYS.map(VirtualKeycode) {
                    for modifiers in [CarbonModifiers::empty(), CarbonModifiers::SHIFT] {
                        for action in ACTIONS {
                            for dead_keys in [true, false] {
                                let key = Keystroke {
                                    code,
                                    action,
                                    modifiers,
                                    keyboard_type: ANSI,
                                    dead_keys,
                                };
                                let after = self.compare::<20>(key, state);
                                if seen.insert(after) {
                                    waiting.insert(after);
                                }
                            }
                        }
                    }
                }
            }
            seen.len()
        }
    }

    fn installed_layouts() -> BTreeMap<String, HostLayout> {
        InputSource::installed()
            .unwrap()
            .into_iter()
            .filter_map(|source| Some((source.id().unwrap()?, source.layout().unwrap()?)))
            .collect()
    }

    fn every_installed_layout_translates_as_the_mac_does(layouts: BTreeMap<String, HostLayout>) {
        let started = Instant::now();
        assert!(layouts.len() >= LEAST_LAYOUTS, "{} layouts", layouts.len());
        let (mut compared, mut states) = (0, BTreeMap::new());
        let mut damaged = Vec::new();
        for (id, host) in layouts {
            let ours =
                Layout::parse(&host.to_bytes()).unwrap_or_else(|error| panic!("{id}: {error}"));
            let mut pair = Pair {
                id,
                host,
                ours,
                compared: 0,
                damaged: 0,
            };
            let left = pair.compare_all_keys();
            let count = pair.compare_dead_keys(left);
            compared += pair.compared;
            if pair.damaged > 0 {
                damaged.push(format!("{} ({})", pair.id, pair.damaged));
            }
            states.insert(pair.id, count);
        }
        // German has dead keys and so does US (Option-E), so both went through the second half too.
        for id in [US, GERMAN] {
            assert!(states[id] > 0, "{id} has no dead keys");
        }
        println!(
            "{} layouts, {} dead-key states, {compared} translations: all as the Mac's, in {:.1} s",
            states.len(),
            states.values().sum::<usize>(),
            started.elapsed().as_secs_f32()
        );
        println!("both sides refuse some keys of: {}", damaged.join(", "));
    }

    /// The key events that Big Sur's WindowServer was recorded sending. They were translated with the US layout.
    fn recorded_key_events() -> Vec<EventRecord> {
        let bytes = |line: &str| -> Vec<u8> {
            (0..line.len() / 2)
                .map(|at| u8::from_str_radix(&line[at * 2..at * 2 + 2], 16).unwrap())
                .collect()
        };
        RECORDED
            .lines()
            .filter(|line| !line.starts_with('#'))
            .flat_map(|line| events(&bytes(line)))
            .filter(|event| matches!(event.event_type(), Some(10 | 11)))
            .collect()
    }

    fn events(stream: &[u8]) -> Vec<EventRecord> {
        let records = StreamRecord::decode_stream(stream).unwrap();
        records
            .iter()
            .filter_map(StreamRecord::as_event)
            .cloned()
            .collect()
    }

    struct NoPixels;

    impl Backings for NoPixels {
        fn map(&mut self, _: WindowKey) {}
        fn unmap(&mut self, _: WindowKey) {}
        fn store(&mut self, _: WindowKey, _: PixelSize, _: u32, _: &[u8]) {}
        fn pixels(&self, _: WindowKey) -> Option<&[u8]> {
            None
        }
    }

    /// A server whose front app is a Mach client.
    struct Session {
        server: MachWindowServer<NoPixels>,
        client: ConnectionId,
    }

    impl Session {
        const PID: Pid = Pid(980);

        fn new(layout: Vec<u8>) -> Self {
            let mut server = MachWindowServer::new(
                Config {
                    desktop: DesktopSize::new(1280, 800),
                    scale: DisplayScale::new(1),
                    keyboard_layout: "us".to_owned(),
                    hotkeys: false,
                },
                SessionUser::default(),
                NoPixels,
            );
            let client = server.connect().unwrap();
            let mut session = Self { server, client };
            let psn = ProcessSerialNumber { high: 0, low: 9 };
            session.ask(
                PortKind::Session,
                &NewConnectionPort {
                    event_port: PortHandle(3),
                    bundle: "com.apple.calculator".into(),
                    flags: ClientFlags([0, 0, 1]),
                },
            );
            session.ask(
                PortKind::Connection,
                &CreateApplication {
                    psn,
                    pid: Self::PID,
                    name: "Calculator".into(),
                    constants: [Word(0); 3],
                    trailer: [Word(0); 3],
                },
            );
            session.ask(
                PortKind::Connection,
                &SetFrontProcess {
                    psn,
                    options: Word(0),
                    window: Word(0),
                },
            );
            session.ask(
                PortKind::Connection,
                &SetKeyTranslationTable { table: layout },
            );
            session.fetch();
            session
        }

        fn ask(&mut self, port: PortKind, request: &impl RequestMessage) -> Vec<Vec<u8>> {
            let payload = request.encode();
            let message = ClientMessage::MachRequest {
                port,
                msgh_id: Message::parse(&payload).unwrap().header.id,
                len: payload.len() as u32,
            };
            let header = Header {
                pid: Self::PID,
                seq: Seq(1),
            };
            let fx = self.server.handle(self.client, header, message, &payload);
            fx.deliveries
                .into_iter()
                .filter(|delivery| matches!(delivery.message, ServerMessage::MachReply { .. }))
                .map(|delivery| delivery.payload)
                .collect()
        }

        fn fetch(&mut self) -> Vec<EventRecord> {
            let replies = self.ask(PortKind::Connection, &GetPortStreamOutofline);
            let message = Message::parse(&replies[0]).unwrap();
            events(message.region(0).unwrap_or(&[]))
        }

        fn key(&mut self, code: EvdevCode, down: bool) {
            let input = Input::Key {
                code: code.xkb(),
                down,
            };
            let _ = self.server.input(input, HostTime::default());
        }
    }

    fn the_us_layout_gives_the_recorded_character_fields(us: Vec<u8>) {
        const CHARACTER_FIELDS: [u16; 7] = [
            field::KEY_CHARACTER_SET,
            field::KEY_CHARACTER,
            field::KEY_PLAIN_CHARACTER,
            field::KEY_79,
            field::KEY_CONTENTS,
            field::KEY_DEAD_STATE,
            field::KEY_TEXT,
        ];
        let recorded = recorded_key_events();
        assert_eq!(recorded.len(), 72);
        let mut session = Session::new(us);
        for theirs in &recorded {
            let virtual_code = theirs.get_int(field::KEY_CODE).unwrap();
            let code = (0..256)
                .map(EvdevCode)
                .find(|&code| {
                    Key::from_evdev(code).is_some_and(|key| u32::from(key.code.0) == virtual_code)
                })
                .unwrap();
            let modifier = match theirs.get_int(field::FLAGS).unwrap() {
                0 => None,
                0x2_0000 => Some(EvdevCode::from_key(KeyCode::KEY_LEFTSHIFT)),
                0x10_0000 => Some(EvdevCode::from_key(KeyCode::KEY_LEFTMETA)),
                flags => panic!("{flags:#x}"),
            };
            for (code, down) in [
                (modifier, true),
                (Some(code), true),
                (Some(code), false),
                (modifier, false),
            ] {
                if let Some(code) = code {
                    session.key(code, down);
                }
            }
            let ours = session.fetch();
            let ours = ours
                .iter()
                .find(|event| event.event_type() == theirs.event_type())
                .unwrap();
            for id in CHARACTER_FIELDS {
                assert_eq!(
                    ours.get(id),
                    theirs.get(id),
                    "field {id} of key {virtual_code}: {theirs:?}"
                );
            }
        }
        println!(
            "{} recorded key events: the same character fields",
            recorded.len()
        );
    }

    pub(super) fn main() {
        let layouts = installed_layouts();
        the_us_layout_gives_the_recorded_character_fields(layouts[US].to_bytes());
        every_installed_layout_translates_as_the_mac_does(layouts);
    }
}
