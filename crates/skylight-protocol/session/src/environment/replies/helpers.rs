//! The recorded data that a session reply carries.

use sugarplum_skylight_protocol_base::formats::plist::Plist;

/// The input devices of the Big Sur reference VM as `GetDevices` answered it: a binary plist of 827 bytes, the reply to all
/// 11 requests (identical in the 6 whose region the dump kept), with `SLKeyboardDeviceIDs`, `SLMouseDeviceIDs`, `SLDefaultKeyboardID` and a
/// `SLDeviceDictionaries` entry per device (product, vendor, usage pairs). Recorded constant: it names a QEMU
/// keyboard and tablet.
pub const RECORDED_DEVICES: Plist =
    Plist::from_static(include_bytes!("../../recorded/devices.plist"));
