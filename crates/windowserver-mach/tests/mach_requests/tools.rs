//! The harness's tools: screenshots and the window list.

use sugarplum_models::{
    ConnectionId, Pid, PixelSize, ScreenshotError, ScreenshotFlags, Seq, Stride,
};
use sugarplum_protocol::{ClientMessage, Header, ServerMessage};
use sugarplum_windowserver_mach::{Delivery, MachWindowServer, Outgoing};

use crate::support::{NoPixels, client_with_window, presenter, server};

const APP: u32 = 1900;
const SEQ: Seq = Seq(7);

type Server = MachWindowServer<NoPixels>;

/// What a tool's connection asks, with the pid of an app that is connected in its header.
fn ask(server: &mut Server, tool: ConnectionId, message: ClientMessage) -> Outgoing {
    let header = Header {
        pid: Pid(APP),
        seq: SEQ,
    };
    server.handle(tool, header, message, &[])
}

fn screenshot(name: &str) -> ClientMessage {
    ClientMessage::Screenshot {
        name: name.into(),
        flags: ScreenshotFlags::CURSOR,
    }
}

fn window_list(name: &str) -> ClientMessage {
    ClientMessage::WindowList { name: name.into() }
}

/// The one message in the effects, which must be for the tool and answer its request.
fn refusal(fx: &Outgoing, tool: ConnectionId) -> ScreenshotError {
    assert!(fx.screenshots.is_empty() && fx.window_lists.is_empty());
    let [Delivery { to, message, .. }] = &fx.deliveries[..] else {
        panic!("one answer expected: {:?}", fx.deliveries)
    };
    assert_eq!(*to, tool);
    match message {
        ServerMessage::Screenshot {
            seq: SEQ,
            result: Err(error),
            ..
        }
        | ServerMessage::WindowList {
            seq: SEQ,
            result: Err(error),
            ..
        } => *error,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_bad_file_name_is_answered_at_once() {
    let mut server = server();
    let tool = server.connect().unwrap();
    for message in [screenshot("../a.png"), window_list("../w.json")] {
        let fx = ask(&mut server, tool, message);
        assert_eq!(refusal(&fx, tool), ScreenshotError::Name);
    }
}

#[test]
fn a_tool_gets_its_answer_and_is_not_taken_for_the_app_whose_pid_it_names() {
    let mut server = server();
    let (app, wid) = client_with_window(&mut server, APP);
    let tool = server.connect().unwrap();

    let fx = ask(&mut server, tool, screenshot("a.png"));
    assert!(fx.deliveries.is_empty(), "{:?}", fx.deliveries);
    let request = &fx.screenshots[0];
    assert_eq!(request.name, "a.png");
    assert!(request.wants_cursor() && !request.wants_output());
    let answer = request.answer(Ok(()), (1280, 800));
    assert_eq!(answer.to, tool);
    assert!(matches!(
        answer.message,
        ServerMessage::Screenshot {
            seq: SEQ,
            result: Ok(()),
            width: 1280,
            height: 800
        }
    ));

    let fx = ask(&mut server, tool, window_list("w.json"));
    assert!(fx.deliveries.is_empty(), "{:?}", fx.deliveries);
    let request = &fx.window_lists[0];
    assert_eq!(request.name, "w.json");
    let list: serde_json::Value = serde_json::from_str(&request.json).unwrap();
    assert_eq!((&list["count"], request.count), (&1.into(), 1));
    assert_eq!(list["windows"][0]["number"], wid.0);
    let answer = request.answer(Ok(()));
    assert_eq!(answer.to, tool);
    assert!(matches!(
        answer.message,
        ServerMessage::WindowList {
            seq: SEQ,
            result: Ok(()),
            count: 1
        }
    ));

    // The app's process still has the one connection, and goes with it.
    assert_eq!(server.server().pid_of(tool), None);
    let _ = server.disconnect(app);
    assert!(!server.server().is_connected(Pid(APP)));
}

#[test]
fn a_presenter_may_not_ask_and_a_frame_of_no_presenter_is_dropped() {
    let mut server = server();
    let (app, wid) = client_with_window(&mut server, APP);
    let presenting = presenter(&mut server, APP);
    for message in [screenshot("a.png"), window_list("w.json")] {
        let fx = ask(&mut server, presenting, message);
        assert!(fx.deliveries.is_empty());
        assert!(fx.screenshots.is_empty() && fx.window_lists.is_empty());
    }
    let stranger = server.connect().unwrap();
    for sender in [app, stranger] {
        let frame = ClientMessage::Flush {
            wid,
            size: PixelSize::new(1, 1),
            stride: Stride(4),
            generation: 1,
            frame: 1,
        };
        let fx = ask(&mut server, sender, frame);
        assert!(fx.deliveries.is_empty() && !fx.redraw);
    }
}
