use sugarplum_models::{PortHandle, UpdateSeed};
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::*;

#[test]
fn a_reenable_request_keeps_its_two_ports_apart() {
    let request = ReenableUpdateForConnectionSync {
        coalescing_port: PortHandle(4),
        semaphore: PortHandle(7),
        seed: UpdateSeed(0x25),
    };
    let bytes = RequestMessage::encode(&request);
    assert_eq!(bytes.len(), 64);
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!((word(28), word(40), word(60)), (4, 7, 0x25));
    let message = Message::parse(&bytes).unwrap();
    assert_eq!(
        ReenableUpdateForConnectionSync::decode(&message),
        Ok(request)
    );
}
