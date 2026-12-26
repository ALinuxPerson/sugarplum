//! Property lists that need the recorded ones of `connection` and `session`, or a request to carry them.

use sugarplum_skylight_protocol::connection::RegisterColorSpace;
use sugarplum_skylight_protocol::formats::plist::{Plist, Value};
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;

/// [`Plist::read`] of bytes the tests craft or change.
fn read(bytes: &[u8]) -> Option<Value> {
    Plist::from(bytes.to_vec()).read()
}

/// The bytes of [`Plist::write`].
fn write(value: &Value) -> Vec<u8> {
    Plist::write(value).as_bytes().to_vec()
}

#[test]
fn the_recorded_color_spaces_and_devices_read() {
    for id in sugarplum_skylight_protocol::connection::RECORDED_COLOR_SPACES {
        let color_space =
            sugarplum_skylight_protocol::connection::recorded_color_space(id).unwrap();
        assert!(color_space.is_readable(), "color space {:#x}", id.0);
    }
    assert!(
        sugarplum_skylight_protocol::session::RECORDED_DEVICES
            .read()
            .is_some()
    );
}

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

#[test]
fn a_constant_equals_the_same_bytes_from_a_vec() {
    const DEVICES: Plist = sugarplum_skylight_protocol::session::RECORDED_DEVICES;
    assert_eq!(DEVICES, Plist::from(DEVICES.as_bytes().to_vec()));
    assert_eq!(Plist::from_static(b""), Plist::default());
}

#[test]
fn hostile_plists_are_refused_without_panicking() {
    assert_eq!(read(b""), None);
    assert_eq!(read(b"nope"), None);
    assert_eq!(read(b"bplist00"), None);
    // The object count, the root's index and the table's offset, near the top of the range.
    let plist = write(&Value::from("abc"));
    for back in [24, 16, 8] {
        for number in [u64::MAX, 1 << 63, 1 << 32] {
            let mut plist = plist.clone();
            let at = plist.len() - back;
            plist[at..at + 8].copy_from_slice(&number.to_be_bytes());
            assert_eq!(read(&plist), None, "{number:#x} at {back} from the end");
        }
    }
    // Widths of the offsets and of the references that the crate does not read.
    for back in [26, 25] {
        for width in [0, 5, 9, 0xff] {
            let mut plist = plist.clone();
            let at = plist.len() - back;
            plist[at] = width;
            assert_eq!(read(&plist), None, "width {width} at {back} from the end");
        }
    }
    // Cut short anywhere.
    let devices = sugarplum_skylight_protocol::session::RECORDED_DEVICES;
    let plist = devices.as_bytes();
    for length in 0..plist.len() {
        assert_eq!(read(&plist[..length]), None, "{length} bytes");
    }
}
