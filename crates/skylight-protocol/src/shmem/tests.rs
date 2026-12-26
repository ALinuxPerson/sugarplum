use super::*;
use crate::message::{Disposition, Message, encode_request};
use crate::request::{Call, decode};
use crate::routine::ReplyMessage;
use sugarplum_models::{MessageId, PortHandle, PortKind};

/// Requests and replies of the three routines as Big Sur's WindowServer handled them (recording
/// `goal27-mig-paired`).
mod recorded {
    pub(super) const EVENT_SHMEM: [u8; 24] = [
        0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x8f, 0x6c, 0x01, 0x00, 0x03, 0x21, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x6e, 0x74, 0x00, 0x00,
    ];
    pub(super) const EVENT_SHMEM_REPLY: [u8; 52] = [
        0x12, 0x00, 0x00, 0x80, 0x34, 0x00, 0x00, 0x00, 0x8f, 0x6c, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xd2, 0x74, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x53, 0x82,
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00, 0x1f, 0xc3, 0x01, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00,
    ];
    pub(super) const DISPLAY_SHMEM: [u8; 24] = [
        0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x23, 0xc3, 0x01, 0x00, 0x03, 0x21, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x7d, 0x00, 0x00,
    ];
    pub(super) const DISPLAY_SHMEM_REPLY: [u8; 64] = [
        0x12, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0x00, 0x23, 0xc3, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x6a, 0x7d, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x57, 0x82,
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00, 0x93, 0x6c, 0x01, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00, 0x7b, 0x43, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x11, 0x00,
    ];
    pub(super) const REALTIME_INFO_SHMEM: [u8; 24] = [
        0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x27, 0x43, 0x01, 0x00, 0x03, 0x21, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x6f, 0x74, 0x00, 0x00,
    ];
    pub(super) const REALTIME_INFO_SHMEM_REPLY: [u8; 40] = [
        0x12, 0x00, 0x00, 0x80, 0x28, 0x00, 0x00, 0x00, 0x27, 0x43, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xd3, 0x74, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x27, 0xc3,
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00,
    ];
}

#[test]
fn the_shmem_requests_decode_and_their_replies_are_port_descriptors_only() {
    for (raw, reply, ports) in [
        (
            &recorded::EVENT_SHMEM[..],
            &recorded::EVENT_SHMEM_REPLY[..],
            2,
        ),
        (
            &recorded::DISPLAY_SHMEM[..],
            &recorded::DISPLAY_SHMEM_REPLY[..],
            3,
        ),
        (
            &recorded::REALTIME_INFO_SHMEM[..],
            &recorded::REALTIME_INFO_SHMEM_REPLY[..],
            1,
        ),
    ] {
        let payload =
            encode_request::<()>(raw, |_, _, _| Ok(PortHandle(1)), |_, _, _| unreachable!())
                .unwrap();
        let id = Message::parse(&payload).unwrap().header.id;
        assert!(matches!(
            decode(PortKind::Session, id, &payload),
            Ok(Call::GetEventShmem(_)
                | Call::GetDisplayShmem(_)
                | Call::GetRealtimeDisplayInfoShmem(_))
        ));
        // Ports in the recorded reply: all , with no body after the descriptors.
        let recorded = Message::parse(reply).unwrap();
        assert_eq!(recorded.descriptors.len(), ports);
        assert!(recorded.body.is_empty());
        assert!(recorded.descriptors.iter().all(|d| matches!(
            d,
            crate::message::Descriptor::Port {
                disposition: Disposition::MoveSend,
                ..
            }
        )));
    }
}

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
