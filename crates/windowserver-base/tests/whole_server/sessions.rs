//! Which process a connection is of.

use sugarplum_models::Pid;

use crate::support::{Client, connect, open, register, server};

#[test]
fn a_connection_is_of_one_process_for_good() {
    let mut server = server();
    let Client { id, pid } = open(&mut server, 10);
    assert_eq!(server.pid_of(id), None);
    assert!(!server.is_connected(pid));
    assert!(!register(
        &mut server,
        Client {
            id,
            pid: Pid::default()
        }
    ));
    assert!(register(&mut server, Client { id, pid }));
    for again in [pid, Pid(11)] {
        assert!(!register(&mut server, Client { id, pid: again }));
    }
    assert_eq!(server.pid_of(id), Some(pid));

    // The process is connected for as long as it has a connection.
    let second = connect(&mut server, 10);
    let _ = server.disconnect(id);
    assert!(!register(&mut server, Client { id, pid }));
    assert!(server.is_connected(pid));
    let _ = server.disconnect(second.id);
    assert!(!server.is_connected(pid));
}
