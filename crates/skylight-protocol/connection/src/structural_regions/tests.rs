use sugarplum_models::{ContextId, StructuralRegionId, StructuralRegionType, WindowBox, WindowId};
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::*;

#[test]
fn a_regions_pressure_configuration_is_out_of_line() {
    // No recording has this request: the layout is from the disassembly of the client and the stub.
    let request = TrackingRegionSetForceConfig {
        id: StructuralRegionId(0x3325),
        configuration: vec![7; 5].into(),
    };
    let payload = request.encode();
    let message = Message::parse(&payload).unwrap();
    assert_eq!(message.header.size, 64);
    assert_eq!(message.region(0), Some(&[7; 5][..]));
    assert_eq!(
        message.body[8..],
        [0x3325, 0, 5_u32].map(u32::to_le_bytes).concat()
    );
    assert_eq!(TrackingRegionSetForceConfig::decode(&message), Ok(request));
}

#[test]
fn a_region_names_the_region_or_the_layer_context_it_is_in() {
    let bounds = WindowBox::new(euclid::point2(0, 0), euclid::point2(10, 10));
    let shape = Region::from_box(bounds);
    let count = shape.encode().len() as u32;
    let request = AddStructuralRegionOfType {
        kind: StructuralRegionType::Tracking,
        wid: WindowId(0x64),
        parent: StructuralRegionId(0x2_0000_0001),
        layer_context: ContextId(0x75ec_ef90),
        shape,
        after_count: 0,
        id: StructuralRegionId(0x3325),
    };
    let payload = request.encode();
    let message = Message::parse(&payload).unwrap();
    assert_eq!(message.header.size, 88);
    let words = [1, 0x64, 1, 2, 0x75ec_ef90, count, 0, 0x3325, 0];
    assert_eq!(message.body[8..], words.map(u32::to_le_bytes).concat());
    assert_eq!(
        AddStructuralRegionOfType::decode(&message),
        Ok(request.clone())
    );

    // A type that does not exist is kept as it was sent.
    for (kind, word) in [
        (StructuralRegionType::Structural, 0),
        (StructuralRegionType::Other(2), 2),
        (StructuralRegionType::Other(u32::MAX), u32::MAX),
    ] {
        let request = AddStructuralRegionOfType {
            kind,
            ..request.clone()
        };
        let payload = request.encode();
        let message = Message::parse(&payload).unwrap();
        assert_eq!(message.body[8..12], word.to_le_bytes());
        assert_eq!(AddStructuralRegionOfType::decode(&message), Ok(request));
    }
}
