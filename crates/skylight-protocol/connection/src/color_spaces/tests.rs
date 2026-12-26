use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::*;

#[test]
fn bytes_that_do_not_read_are_carried_unchanged() {
    for bytes in [&b""[..], b"nope", b"bplist00 nothing"] {
        let plist = Plist::from(bytes.to_vec());
        assert_eq!(plist.read(), None);
        let request = RegisterColorSpace {
            color_space: plist.into(),
        };
        let payload = request.encode();
        let message = Message::parse(&payload).unwrap();
        assert_eq!(message.region(0), Some(bytes));
        let decoded = RegisterColorSpace::decode(&message).unwrap();
        assert_eq!(decoded, request);
        assert_eq!(decoded.color_space.as_ref(), bytes);
    }
}
