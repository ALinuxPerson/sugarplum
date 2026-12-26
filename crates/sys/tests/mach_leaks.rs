//! Every owned Mach type releases what it owns: the task's port names and untagged mapped memory come back to where
//! they were after each scenario. This test has its own `main` and runs the scenarios one at a time on one thread,
//! because the counts are of the whole process and another thread's ports or regions would move them.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    imp::main()
}

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod imp {
    use std::process::ExitCode;
    use std::time::Duration;

    use sugarplum_models::PortName;
    use sugarplum_sys::mach::{
        Access, Destination, MemoryObject, OutgoingMessage, PortSet, ReceiveRight, ReceivedMessage,
        Semaphore, SendRight, bootstrap_look_up_service, bootstrap_register_service, is_mapped,
        mapped_bytes, port_name_count, receive, signal_semaphore,
    };

    /// What a scenario may leave in untagged memory: nothing like the 100 kB regions it moves around.
    const MEMORY_SLACK: u64 = 64 * 1024;
    /// The size of a header, as `mach_msg_header_t`.
    const HEADER: usize = 24;

    /// A bare message of `payload` after the header.
    fn simple(id: i32, payload: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0u8; HEADER];
        bytes[4..8].copy_from_slice(&((HEADER + payload.len()) as u32).to_ne_bytes());
        bytes[20..24].copy_from_slice(&id.to_ne_bytes());
        bytes.extend_from_slice(payload);
        bytes
    }

    /// A complex message with one port descriptor and one out-of-line one.
    fn complex(id: i32) -> Vec<u8> {
        let mut body = 2u32.to_ne_bytes().to_vec();
        body.extend_from_slice(&[0u8; 12]);
        let mut region = [0u8; 16];
        region[11] = 1;
        body.extend_from_slice(&region);
        let mut bytes = simple(id, &body);
        bytes[..4].copy_from_slice(&0x8000_0000u32.to_ne_bytes());
        bytes
    }

    fn queue() -> (ReceiveRight, SendRight) {
        let receive = ReceiveRight::allocate().unwrap();
        let send = receive.make_send().unwrap();
        (receive, send)
    }

    fn receive_one(port: &ReceiveRight) -> ReceivedMessage {
        receive(port, Some(Duration::from_secs(1))).unwrap()
    }

    /// A complex message with one out-of-line descriptor of type `kind`.
    fn one_region(kind: u8) -> Vec<u8> {
        let mut body = 1u32.to_ne_bytes().to_vec();
        let mut region = [0u8; 16];
        region[11] = kind;
        body.extend_from_slice(&region);
        let mut bytes = simple(5, &body);
        bytes[..4].copy_from_slice(&0x8000_0000u32.to_ne_bytes());
        bytes
    }

    /// Send a message whose only descriptor is of type `kind` and filled by `fill`, drop it as received, and require that
    /// the region the kernel mapped for it is gone.
    fn unmaps_its_region(
        what: &str,
        kind: u8,
        fill: impl FnOnce(&mut OutgoingMessage),
    ) -> Result<(), String> {
        let (receive, send) = queue();
        let mut message = OutgoingMessage::from_bytes(&one_region(kind))
            .unwrap()
            .to(Destination::Send(&send));
        fill(&mut message);
        message.send(Duration::from_secs(1)).unwrap();
        let message = receive_one(&receive);
        let at = HEADER + 4;
        let address = u64::from_ne_bytes(message.bytes()[at..at + 8].try_into().unwrap());
        assert!(is_mapped(address), "{what}: no region at {address:#x}");
        drop(message);
        if is_mapped(address) {
            return Err(format!("{what} is still mapped at {address:#x}"));
        }
        println!("{what} is unmapped with its message: ok");
        Ok(())
    }

    /// Run `scenario` once to warm up whatever the process keeps for good (a thread's reply port, the bootstrap
    /// connection), then count before and after 20 more runs.
    fn leaks_nothing(name: &str, mut scenario: impl FnMut()) -> Result<(), String> {
        scenario();
        let (names, memory) = (port_name_count().unwrap(), mapped_bytes());
        for _ in 0..20 {
            scenario();
        }
        let (after_names, after_memory) = (port_name_count().unwrap(), mapped_bytes());
        if after_names != names {
            return Err(format!("{names} port names before, {after_names} after"));
        }
        if after_memory > memory + MEMORY_SLACK {
            return Err(format!(
                "{memory} bytes mapped before, {after_memory} after"
            ));
        }
        println!("{name}: {names} names and {memory} bytes before and after 20 rounds: ok");
        Ok(())
    }

    type Scenario = fn() -> Result<(), String>;

    pub fn main() -> ExitCode {
        let scenarios: Vec<(&str, Scenario)> = vec![
            ("a receive right and its send rights", || {
                leaks_nothing("a receive right and its send rights", || {
                    let receive = ReceiveRight::allocate().unwrap();
                    let send = receive.make_send().unwrap();
                    let second = send.clone_right().unwrap();
                    drop((send, second, receive));
                })
            }),
            ("a dead name", || {
                leaks_nothing("a dead name", || {
                    let receive = ReceiveRight::allocate().unwrap();
                    let send = receive.make_send().unwrap();
                    drop(receive);
                    drop(send);
                })
            }),
            ("a semaphore and a right to it", || {
                leaks_nothing("a semaphore and a right to it", || {
                    let semaphore = Semaphore::new().unwrap();
                    let sent = semaphore.right().clone_right().unwrap();
                    signal_semaphore(&sent).unwrap();
                    // The right outlives the semaphore, as the relay's does when a client is gone.
                    drop(semaphore);
                    drop(sent);
                })
            }),
            ("a port set", || {
                leaks_nothing("a port set", || {
                    let set = PortSet::allocate().unwrap();
                    let member = ReceiveRight::allocate().unwrap();
                    set.add(&member).unwrap();
                })
            }),
            ("no-senders registration", || {
                leaks_nothing("no-senders registration", || {
                    let port = ReceiveRight::allocate().unwrap();
                    let notify = ReceiveRight::allocate().unwrap();
                    port.request_no_senders(&notify).unwrap();
                    port.request_no_senders(&notify).unwrap();
                })
            }),
            ("bootstrap register and look up", || {
                let mut round = 0;
                leaks_nothing("bootstrap register and look up", || {
                    round += 1;
                    let port = ReceiveRight::allocate().unwrap();
                    let send = port.make_send().unwrap();
                    let name = format!("org.sugarplum.sys-leak.{}.{round}", std::process::id());
                    bootstrap_register_service(&name, &send).unwrap();
                    let found = bootstrap_look_up_service(&name).unwrap();
                    assert_ne!(found.name(), PortName::NULL);
                })
            }),
            ("memory entries", || {
                leaks_nothing("memory entries", || {
                    let object = MemoryObject::create(100).unwrap();
                    let one = object.client_entry(Access::ReadOnly).unwrap();
                    let two = object.client_entry(Access::ReadWrite).unwrap();
                    drop((one, two, object));
                })
            }),
            ("a received message dropped whole", || {
                let (receive, send) = queue();
                leaks_nothing("a received message dropped whole", || {
                    let other = ReceiveRight::allocate().unwrap();
                    let mut message = OutgoingMessage::from_bytes(&complex(5))
                        .unwrap()
                        .to(Destination::Send(&send));
                    message.move_right(0, other.make_send().unwrap()).unwrap();
                    message.region(1, &vec![7; 100_000]).unwrap();
                    message.send(Duration::from_secs(1)).unwrap();
                    let message = receive_one(&receive);
                    assert_eq!(message.descriptor_count(), 2);
                })
            }),
            // By address, because which regions `mapped_bytes` can see depends on the macOS version.
            ("regions of a received message dropped whole", || {
                for size in [4096, (16 << 20) + 1] {
                    unmaps_its_region(&format!("a region of {size} bytes"), 1, |message| {
                        message.region(0, &vec![7; size]).unwrap();
                    })?;
                }
                Ok(())
            }),
            ("volatile regions of a received message", || {
                for size in [4096, (16 << 20) + 1] {
                    unmaps_its_region(
                        &format!("a volatile region of {size} bytes"),
                        1,
                        |message| message.volatile_region(0, &vec![7; size]).unwrap(),
                    )?;
                }
                Ok(())
            }),
            ("out-of-line ports of a received message", || {
                let (_other, right) = queue();
                unmaps_its_region("an array of ports", 2, |message| {
                    message.ool_ports(0, &[&right, &right]).unwrap();
                })
            }),
            ("a failed send to a dead port", || {
                leaks_nothing("a failed send to a dead port", || {
                    let (dead, dead_send) = queue();
                    drop(dead);
                    let other = ReceiveRight::allocate().unwrap();
                    let mut message = OutgoingMessage::from_bytes(&complex(5))
                        .unwrap()
                        .to(Destination::Send(&dead_send));
                    message.move_right(0, other.make_send().unwrap()).unwrap();
                    message.region(1, &vec![1; 100_000]).unwrap();
                    assert!(message.send(Duration::ZERO).is_err());
                })
            }),
            ("a send that times out on a full queue", || {
                let (_receive, send) = queue();
                for _ in 0..5 {
                    OutgoingMessage::from_bytes(&simple(1, &[]))
                        .unwrap()
                        .to(Destination::Send(&send))
                        .send(Duration::ZERO)
                        .unwrap();
                }
                leaks_nothing("a send that times out on a full queue", || {
                    let other = ReceiveRight::allocate().unwrap();
                    let mut message = OutgoingMessage::from_bytes(&complex(5))
                        .unwrap()
                        .to(Destination::Send(&send));
                    message.move_right(0, other.make_send().unwrap()).unwrap();
                    message.region(1, &vec![1; 100_000]).unwrap();
                    let error = message.send(Duration::ZERO).unwrap_err();
                    assert!(error.is_send_timeout(), "{error}");
                })
            }),
            ("an unsent outgoing message", || {
                let (_receive, send) = queue();
                leaks_nothing("an unsent outgoing message", || {
                    let other = ReceiveRight::allocate().unwrap();
                    let mut message = OutgoingMessage::from_bytes(&complex(5))
                        .unwrap()
                        .to(Destination::Send(&send));
                    message.move_right(0, other.make_send().unwrap()).unwrap();
                    message.region(1, &vec![1; 100_000]).unwrap();
                })
            }),
            ("a reply right sent to a port that is gone", || {
                // The client's port is gone when the reply is sent: the send fails and the right is released.
                let (server, server_send) = queue();
                leaks_nothing("a reply right sent to a port that is gone", || {
                    let client = ReceiveRight::allocate().unwrap();
                    OutgoingMessage::from_bytes(&simple(100, &[]))
                        .unwrap()
                        .to(Destination::Send(&server_send))
                        .reply_to(&client, true)
                        .send(Duration::from_secs(1))
                        .unwrap();
                    let mut message = receive_one(&server);
                    let reply = message.take_reply().unwrap();
                    drop(client);
                    // The kernel drops a message to a send-once right whose port is gone and reports success; either
                    // result is fine, and nothing may leak.
                    let _ = OutgoingMessage::from_bytes(&simple(200, &[]))
                        .unwrap()
                        .to(Destination::Reply(reply))
                        .send(Duration::ZERO);
                })
            }),
        ];
        let mut failed = false;
        for (name, scenario) in scenarios {
            if let Err(error) = scenario() {
                eprintln!("FAILED {name}: {error}");
                failed = true;
            }
        }
        if failed {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        }
    }
}
