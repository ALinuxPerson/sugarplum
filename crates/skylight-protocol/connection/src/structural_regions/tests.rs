use sugarplum_models::StructuralRegionId;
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
