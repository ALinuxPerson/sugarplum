//! The recorded data that a session reply carries, and the property list that describes the session.

use sugarplum_models::SessionId;
use sugarplum_skylight_protocol_base::formats::plist::{Dictionary, Plist, Value};

use crate::{CopySessionClientDictionary, SessionUser};

/// The input devices of the Big Sur reference VM as `GetDevices` answered it: a binary plist of 827 bytes, the reply to all
/// 11 requests (identical in the 6 whose region the dump kept), with `SLKeyboardDeviceIDs`, `SLMouseDeviceIDs`, `SLDefaultKeyboardID` and a
/// `SLDeviceDictionaries` entry per device (product, vendor, usage pairs). Recorded constant: it names a QEMU
/// keyboard and tablet.
pub const RECORDED_DEVICES: Plist =
    Plist::from_static(include_bytes!("../../recorded/devices.plist"));

/// The reply plist of [`CopySessionClientDictionary`]: a dictionary with the keys and types of the recording, in the order the recorded file stores them (a dictionary has
/// no order a reader may rely on). The
/// values are the server's: the console is ours, the session id is [`SessionId::CONSOLE`], the security session and audit
/// ids and the user id are the request's, the group and names are `user`'s (the long name falls back to the short one),
/// login is done, and neither safe boot nor safe login is on.
#[must_use]
pub fn session_dictionary(request: &CopySessionClientDictionary, user: &SessionUser) -> Plist {
    let long_name = if user.long_name.is_empty() {
        &user.short_name
    } else {
        &user.long_name
    };
    let entries: Dictionary = [
        ("kCGSSessionOnConsoleKey", Value::from(true)),
        ("kCGSSessionIDKey", Value::from(SessionId::CONSOLE.0)),
        ("kSCSecuritySessionID", Value::from(request.audit_session)),
        ("kCGSSessionAuditIDKey", Value::from(request.audit_session)),
        ("kCGSSessionUserIDKey", Value::from(request.uid)),
        ("kCGSSessionGroupIDKey", Value::from(user.gid)),
        (
            "kCGSSessionUserNameKey",
            Value::from(user.short_name.as_str()),
        ),
        // This key and the next really are spelled `kCGSession...`, without the second S.
        ("kCGSessionLongUserNameKey", Value::from(long_name.as_str())),
        ("kCGSessionLoginDoneKey", Value::from(true)),
        ("kCGSSessionSystemSafeBoot", Value::from(false)),
        ("kCGSSessionLoginwindowSafeLogin", Value::from(false)),
    ]
    .into_iter()
    .collect();
    Plist::write(&Value::from(entries))
}
