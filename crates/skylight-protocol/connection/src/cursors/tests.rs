use euclid::{point2, size2};
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::*;
use crate::tests::{assert_recorded, words};

/// Dock's cursor for the app switcher, as recorded in `goal27-mig-dock`, without its pixels.
fn docks_cursor() -> RegisterCursorImages {
    let image = |size: u32, first| CursorImage {
        width: size,
        height: size,
        first,
        count: size * size,
    };
    RegisterCursorImages {
        name: "com.apple.cursor.13".into(),
        for_session: true,
        make_current: true,
        size: size2(32.0, 32.0),
        hot_spot: point2(13.0, 8.0),
        frames: 1,
        frame_duration: 0.0,
        images: vec![image(32, 0), image(64, 32 * 32)],
        pixels: vec![0; 0x5000],
    }
}

#[test]
fn a_cursor_is_registered_as_recorded() {
    let cursor = docks_cursor();
    let size = Message::parse(&cursor.encode()).unwrap().header.size;
    assert_eq!(size, 152);
    let name = b"com.apple.cursor.13\0".as_chunks().0.iter();
    let recorded: Vec<_> = [0, 0x14]
        .into_iter()
        .chain(name.map(|&word| u32::from_le_bytes(word)))
        .chain([1, 1, 0x4200_0000, 0x4200_0000, 0x4150_0000, 0x4100_0000])
        .chain([1, 0, 8, 0x20, 0x20, 0, 0x400, 0x40, 0x40, 0x400, 0x1000])
        .chain([0x1400])
        .collect();
    assert_recorded(&cursor, &recorded);
    let reply = ReplyMessage::encode(&RegisterCursorImagesReply {
        seed: CursorSeed(14),
    });
    assert_eq!((reply.len(), words(&reply)), (40, vec![0, 14]));
}

#[test]
fn a_cursors_images_lie_inside_its_pixels() {
    let decode = |image: CursorImage| {
        let cursor = RegisterCursorImages {
            images: vec![image],
            ..docks_cursor()
        };
        let bytes = cursor.encode();
        RegisterCursorImages::decode(&Message::parse(&bytes).unwrap()).map(|_| ())
    };
    let image = |width, height, first| CursorImage {
        width,
        height,
        first,
        count: 0,
    };
    assert_eq!(decode(image(0x1400, 1, 0)), Ok(()), "all of the pixels");
    for outside in [
        image(0x1400, 1, 1),
        image(1, 1, u32::MAX),
        image(u32::MAX, u32::MAX, u32::MAX),
    ] {
        let refused = Err(MigError::CgIllegalArgument);
        assert_eq!(decode(outside), refused, "{outside:?}");
    }
}
