use euclid::point2;
use sugarplum_models::EventMask;
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::*;
use crate::tests::assert_recorded;

#[test]
fn a_background_mask_is_set_alone_or_with_a_shape_as_recorded() {
    // The connections of `goal27-mig-paired-3`: a mask alone, a strip along the top edge, and a shape that is dropped.
    let alone = SetBackgroundEventMaskAndShape {
        mask: EventMask::from_bits_retain(0x400_0014),
        shape: Region::default(),
        sets_shape: false,
    };
    assert_recorded(&alone, &[0x400_0014, 0, 0]);
    let strip = euclid::Box2D::new(point2(0x14, 0), point2(0x4ec, 1));
    let shaped = SetBackgroundEventMaskAndShape {
        mask: EventMask::from_bits_retain(0x340),
        shape: Region::from_box(strip),
        sets_shape: true,
    };
    assert_recorded(&shaped, &[0x340, 0x24, 1]);
    let dropped = SetBackgroundEventMaskAndShape {
        mask: EventMask::empty(),
        shape: Region::default(),
        sets_shape: true,
    };
    assert_recorded(&dropped, &[0, 0, 1]);
    let is_null = |request: SetBackgroundEventMaskAndShape| {
        let bytes = request.encode();
        let message = Message::parse(&bytes).unwrap();
        let read = SetBackgroundEventMaskAndShape::decode(&message).unwrap();
        read.shape.is_null()
    };
    assert_eq!([alone, shaped, dropped].map(is_null), [true, false, true]);
}
