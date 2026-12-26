use sugarplum_models::{PortHandle, Stride};
use sugarplum_skylight_protocol_base::routine::ReplyMessage;

use super::*;

#[test]
fn whole_replies_send_the_port_with_move_send() {
    let info = GetWindowBackingInfoReply {
        info: PortHandle(2),
    };
    let expected = [0x8000_0000, 40, 0, 0, 0, 29383, 1, 2, 0, 0x11_0000];
    assert_eq!(info.encode(), expected.map(u32::to_le_bytes).concat());

    for (has_alpha, word) in [(true, 1), (false, 0)] {
        let port = GetWindowBackingPortReply {
            pixels: PortHandle(2),
            size: 0x4_0000_0003,
            row_bytes: Stride(5),
            has_alpha,
        };
        #[rustfmt::skip]
        let expected = [
            0x8000_0000, 64, 0, 0, 0, 29384, 1,
            2, 0, 0x11_0000,
            0, 1, 3, 4, 5, word,
        ];
        assert_eq!(port.encode(), expected.map(u32::to_le_bytes).concat());
    }
}
