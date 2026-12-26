use sugarplum_models::{
    ColorSpaceId, ConnectionId, DisplayUuid, MessageId, PortHandle, WindowId, WindowLevel,
    WindowTags,
};
use sugarplum_skylight_protocol_base::message::{HEADER_LEN, Message};
use sugarplum_skylight_protocol_base::routine::{Reply, ReplyMessage};

use super::*;

#[test]
fn every_field_of_a_reply_has_its_own_place() {
    fn body(reply: &impl ReplyMessage) -> Vec<u8> {
        Message::parse(&reply.encode()).unwrap().body[8..].to_vec()
    }
    assert_eq!(
        body(&CreateWindowReply {
            state: PortHandle::memory(0).unwrap(),
            wid: WindowId(0x0403_0201),
            connection: ConnectionId(0x0807_0605),
            unknown: 0x0c0b_0a09,
            one: 0x100f_0e0d,
            color_space: ColorSpaceId(0x1413_1211),
        }),
        (1..=20).collect::<Vec<u8>>()
    );
    for (value, byte) in [(true, 1), (false, 0)] {
        let reply = Reply::<WindowIsOrderedIn>::payload(&value).unwrap();
        let body = Message::parse(&reply).unwrap().body;
        assert_eq!(body[8..], [0, 0, 0, 0, byte, 0, 0, 0]);
    }
}

#[test]
fn whole_replies_that_create_a_window_and_that_answer_a_boolean() {
    let create = CreateWindowReply {
        state: PortHandle(2),
        wid: WindowId(3),
        connection: ConnectionId(4),
        unknown: 5,
        one: 6,
        color_space: ColorSpaceId(7),
    };
    #[rustfmt::skip]
    let expected = [
        0x8000_0000, 68, 0, 0, 0, 29563, 1,
        2, 0, 0x11_0000,
        0, 1, 3, 4, 5, 6, 7,
    ];
    assert_eq!(create.encode(), expected.map(u32::to_le_bytes).concat());
    let ordered = Reply::<WindowIsOrderedIn>::payload(&true).unwrap();
    let expected = [0, 40, 0, 0, 0, 29611, 0, 1, 0, 1];
    assert_eq!(ordered, expected.map(u32::to_le_bytes).concat());
}

/// A request in the relay's form, from its words after the header.
pub(crate) fn recorded_request(id: MessageId, words: &[u32]) -> Vec<u8> {
    let size = (HEADER_LEN + size_of_val(words)) as u32;
    [0, size, 0, 0, 0, id.0.cast_unsigned()]
        .iter()
        .chain(words)
        .flat_map(|word| word.to_le_bytes())
        .collect()
}

#[test]
fn the_whole_replies_of_the_getters_that_have_a_value_or_two() {
    fn whole(reply: &impl ReplyMessage, id: u32, words: &[u32]) {
        let size = 36 + 4 * words.len() as u32;
        let expected = [&[0, size, 0, 0, 0, id, 0, 1, 0], words].concat();
        let expected: Vec<u8> = expected.into_iter().flat_map(u32::to_le_bytes).collect();
        assert_eq!(reply.encode(), expected, "{id}");
    }
    for level in [-2_147_483_603, 23, 24, i32::MIN, i32::MAX] {
        let reply = GetWindowLevelReply {
            level: WindowLevel::from(level),
        };
        whole(&reply, 29313, &[level.cast_unsigned()]);
    }
    // The tags past 63 are not sent.
    let mut tags = WindowTags::from_low_u64(0x0807_0605_0403_0201);
    tags.insert(WindowTags::bit(64));
    whole(
        &GetWindowTagsReply { tags },
        29346,
        &[0x0403_0201, 0x0807_0605],
    );
    let color_space = ColorSpaceId(0xdf7d_28d9);
    whole(
        &GetWindowColorProfileReply { color_space },
        29553,
        &[0xdf7d_28d9],
    );
    let holder = ConnectionId(0x3793);
    whole(&GetWindowRightHolderReply { holder }, 29316, &[0x3793]);
    let owner = GetWindowOwnerReply {
        owner: ConnectionId(0x3333),
        access: 0x1_0000,
        sharing: 1,
    };
    whole(&owner, 29370, &[0x3333, 0x1_0000, 1]);
    let display = DisplayUuid::from_bytes(std::array::from_fn(|at| at as u8 + 1));
    let words = [0x0403_0201, 0x0807_0605, 0x0c0b_0a09, 0x100f_0e0d];
    whole(&CopyManagedDisplayForWindowReply { display }, 29671, &words);
}
