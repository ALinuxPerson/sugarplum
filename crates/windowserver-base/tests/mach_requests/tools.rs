//! The harness's tools: screenshots and the window list.

use sugarplum_ipc::{ClientMessage, ServerMessage};
use sugarplum_models::{
    BufferGeneration, ConnectionId, FrameNumber, Pid, PixelSize, ScreenshotError, ScreenshotFlags,
    Stride,
};
use sugarplum_windowserver_base::mach::{Delivery, Outgoing};

use crate::support::{client_with_window, presenter, server};

const APP: u32 = 1900;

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
    let [Delivery { to, message }] = &fx.deliveries[..] else {
        panic!("one answer expected: {:?}", fx.deliveries)
    };
    assert_eq!(*to, tool);
    match message {
        ServerMessage::Screenshot(Err(error)) | ServerMessage::WindowList(Err(error)) => *error,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_bad_file_name_is_answered_at_once() {
    let mut server = server();
    let tool = server.connect().unwrap();
    for message in [screenshot("../a.png"), window_list("../w.json")] {
        let fx = server.handle(tool, message);
        assert_eq!(refusal(&fx, tool), ScreenshotError::Name);
    }
}

#[test]
fn a_tool_gets_its_answer_and_is_not_taken_for_an_app() {
    let mut server = server();
    let (app, wid) = client_with_window(&mut server, APP);
    let tool = server.connect().unwrap();

    let fx = server.handle(tool, screenshot("a.png"));
    assert!(fx.deliveries.is_empty(), "{:?}", fx.deliveries);
    let request = &fx.screenshots[0];
    assert_eq!(request.name.as_str(), "a.png");
    assert!(request.wants_cursor() && !request.wants_output());
    let size = PixelSize::new(1280, 800);
    let answer = request.answer(Ok(size));
    assert_eq!(answer.to, tool);
    assert_eq!(answer.message, ServerMessage::Screenshot(Ok(size)));

    let fx = server.handle(tool, window_list("w.json"));
    assert!(fx.deliveries.is_empty(), "{:?}", fx.deliveries);
    let request = &fx.window_lists[0];
    assert_eq!(request.name.as_str(), "w.json");
    let list: serde_json::Value = serde_json::from_str(&request.json).unwrap();
    assert_eq!((&list["count"], request.count), (&1.into(), 1));
    assert_eq!(list["windows"][0]["number"], wid.0);
    let answer = request.answer(Ok(()));
    assert_eq!(answer.to, tool);
    assert_eq!(answer.message, ServerMessage::WindowList(Ok(1)));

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
        let fx = server.handle(presenting, message);
        assert!(fx.deliveries.is_empty());
        assert!(fx.screenshots.is_empty() && fx.window_lists.is_empty());
    }
    let stranger = server.connect().unwrap();
    for sender in [app, stranger] {
        let frame = ClientMessage::Flush {
            wid,
            size: PixelSize::new(1, 1),
            stride: Stride(4),
            generation: BufferGeneration(1),
            frame: FrameNumber(1),
        };
        let fx = server.handle(sender, frame);
        assert!(fx.deliveries.is_empty() && !fx.redraw);
    }
}
