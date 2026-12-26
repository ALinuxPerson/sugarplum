use sugarplum_models::PortHandle;
use sugarplum_skylight_protocol_base::routine::ReplyMessage;

use super::*;

#[test]
fn the_whole_reply_of_the_display_data_port() {
    let words = [0x8000_0000, 40, 0, 0, 0, 29803, 1, 7, 0, 0x13_0000_u32];
    let page = PortHandle(7);
    let reply = GetRealtimeDisplayDataShmemPortReply { page }.encode();
    assert_eq!(reply, words.map(u32::to_le_bytes).concat());
}
