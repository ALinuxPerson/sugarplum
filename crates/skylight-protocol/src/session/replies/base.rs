//! What the session replies are built with, and the recorded data some of them carry.

use crate::formats::plist::Plist;
use crate::routine::RequestMessage;

/// A routine whose reply is an out-of-line array and a count ([`ArrayReply`](crate::session::ArrayReply)). Big Sur counts bytes in some of these
/// replies and elements in others, so each routine states its own unit.
pub trait ArrayRoutine: RequestMessage {
    /// What the array is: a [`Plist`], a type over one, or `Vec<u8>` for any other format, encoded.
    type Array: AsRef<[u8]>;
    /// How many bytes of the array one unit of the reply's count stands for: 1 where the count is the byte length, the size
    /// of an element where it is the number of elements.
    const BYTES_PER_COUNT: usize;
}

/// The input devices of the Big Sur reference VM as `GetDevices` answered it: a binary plist of 827 bytes, the reply to all
/// 11 requests (identical in the 6 whose region the dump kept), with `SLKeyboardDeviceIDs`, `SLMouseDeviceIDs`, `SLDefaultKeyboardID` and a
/// `SLDeviceDictionaries` entry per device (product, vendor, usage pairs). Recorded constant: it names a QEMU
/// keyboard and tablet.
pub const RECORDED_DEVICES: Plist =
    Plist::from_static(include_bytes!("../../recorded/devices.plist"));
