//! Compares [`sugarplum_keyboard::uchr`] with the Mac's own `UCKeyTranslate` over every keyboard layout macOS has.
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

    use sugarplum_keyboard::KeyTranslation;
    use sugarplum_keyboard::uchr::{
        CarbonModifiers, DeadKeyState, Keystroke, Layout, TranslateError,
    };
    use sugarplum_models::{KeyAction, KeyboardType, VirtualKeycode};
    use sugarplum_sys::hitoolbox::{InputSource, Layout as HostLayout, Translation};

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

    fn the_top_row_tells_layouts_apart(layouts: &BTreeMap<String, HostLayout>) {
        for (id, letters) in [
            (US, "qwertyuiop"),
            (GERMAN, "qwertzuiop"),
            ("com.apple.keylayout.French", "azertyuiop"),
        ] {
            let mut translation = KeyTranslation::default();
            translation.set_table(&layouts[id].to_bytes()).unwrap();
            assert_eq!(translation.top_row(), letters, "{id}");
        }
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

    pub(super) fn main() {
        let layouts = installed_layouts();
        the_top_row_tells_layouts_apart(&layouts);
        every_installed_layout_translates_as_the_mac_does(layouts);
    }
}
