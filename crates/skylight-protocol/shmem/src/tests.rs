use sugarplum_models::{MessageId, PortHandle};
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::ReplyMessage;

use super::*;

#[test]
fn the_replies_name_one_handle_per_page_with_move_send() {
    let handles = |n| {
        (0..n)
            .map(|i| PortHandle::memory(i).unwrap())
            .collect::<Vec<_>>()
    };
    let [a, b] = handles(2)[..] else {
        unreachable!()
    };
    let payload = ReplyMessage::encode(&GetEventShmemReply {
        scoreboard: a,
        event_source: b,
    });
    let message = Message::parse(&payload).unwrap();
    assert_eq!(message.header.size, 52);
    assert_eq!(message.header.id, MessageId(29906));
    assert_eq!(message.port(0), Some(a));
    assert_eq!(message.port(1), Some(b));
    let [a, b, c] = handles(3)[..] else {
        unreachable!()
    };
    let payload = ReplyMessage::encode(&GetDisplayShmemReply {
        state: a,
        read_only_info: b,
        callbacks: c,
    });
    assert_eq!(Message::parse(&payload).unwrap().header.size, 64);
    let payload = ReplyMessage::encode(&GetRealtimeDisplayInfoShmemReply { info: a });
    assert_eq!(Message::parse(&payload).unwrap().header.size, 40);
}

#[test]
fn the_page_sizes_are_the_ones_the_stubs_make_entries_with() {
    assert_eq!(Page::EventScoreboard.size(), 0x400);
    assert_eq!(Page::EventSource.size(), 968);
    assert_eq!(Page::DisplayState.size(), 40);
    assert_eq!(Page::DisplayReadOnlyInfo.size(), 96_256);
    assert_eq!(Page::DisplayCallbacks.size(), 96_284);
    assert_eq!(Page::RealtimeDisplayInfo.size(), 5128);
}

#[test]
fn whole_replies_have_their_pages_in_order() {
    fn payload<const N: usize>(words: [u32; N]) -> Vec<u8> {
        words.map(u32::to_le_bytes).concat()
    }
    let (complex, move_send) = (0x8000_0000, 0x11_0000);
    let event = GetEventShmemReply {
        scoreboard: PortHandle(4),
        event_source: PortHandle(5),
    };
    #[rustfmt::skip]
    let expected = [
        complex, 52, 0, 0, 0, 29906, 2,
        4, 0, move_send,
        5, 0, move_send,
    ];
    assert_eq!(event.encode(), payload(expected));
    let display = GetDisplayShmemReply {
        state: PortHandle(4),
        read_only_info: PortHandle(5),
        callbacks: PortHandle(6),
    };
    #[rustfmt::skip]
    let expected = [
        complex, 64, 0, 0, 0, 32106, 3,
        4, 0, move_send,
        5, 0, move_send,
        6, 0, move_send,
    ];
    assert_eq!(display.encode(), payload(expected));
    let realtime = GetRealtimeDisplayInfoShmemReply {
        info: PortHandle(4),
    };
    assert_eq!(
        realtime.encode(),
        payload([complex, 40, 0, 0, 0, 29907, 1, 4, 0, move_send])
    );
}

#[test]
fn the_whole_reply_of_the_display_data_port() {
    let words = [0x8000_0000, 40, 0, 0, 0, 29803, 1, 7, 0, 0x13_0000_u32];
    let page = PortHandle(7);
    let reply = GetRealtimeDisplayDataShmemPortReply { page }.encode();
    assert_eq!(reply, words.map(u32::to_le_bytes).concat());
}
