//! The connection-level replies that have no type of their own, and the recorded color spaces.

use sugarplum_models::{
    ColorSpaceId, DisplayId, DisplayUuid, PixelSize, PortHandle, ProcessSerialNumber, SessionId,
};

use crate::connection::requests::{
    AcceleratorForDisplayNumber, CopySessionClientDictionary, GetKeyFocusProcess,
    GetRealtimeDisplayDataShmemPort,
};
use crate::connection::{AcceleratorId, SerializedColorSpace, SessionUser};
use crate::formats::plist::{Dictionary, Plist, Value};
use crate::message::{Disposition, MessageBuilder};
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::display_state::{ModelNumber, VendorNumber};
use crate::session::{ArrayReply, ArrayRoutine};
use crate::window::{BoolReply, WordsReply};

/// The most windows the server lists in a [`GetWindowListWithTagsReply`](crate::connection::GetWindowListWithTagsReply), whatever the request's maximum.
pub const MAX_LISTED_WINDOWS: u32 = 1024;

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

/// The recorded `CopyColorSpace` replies: the plist of `0x7ba06ee3` (3834 bytes) and of `0xdf7d28d9` (61 bytes), from
/// the Big Sur reference VM. Recorded constants; the identifiers are `CGColorSpaceGetIdentifier` values.
#[must_use]
pub const fn recorded_color_space(id: ColorSpaceId) -> Option<SerializedColorSpace> {
    let plist = match id.0 {
        0x7ba0_6ee3 => {
            Plist::from_static(include_bytes!("../../recorded/color-space-7ba06ee3.plist"))
        }
        0xdf7d_28d9 => {
            Plist::from_static(include_bytes!("../../recorded/color-space-df7d28d9.plist"))
        }
        _ => return None,
    };
    Some(SerializedColorSpace(plist))
}

/// The color space identifiers of the recording, in the order of the table above.
pub const RECORDED_COLOR_SPACES: [ColorSpaceId; 2] =
    [ColorSpaceId(0x7ba0_6ee3), ColorSpaceId(0xdf7d_28d9)];

/// The reply to [`GetRealtimeDisplayDataShmemPort`]: a port to the page.
///
/// - **Layout:** 40 bytes, complex: one port (`COPY_SEND`) and no body.
#[must_use]
pub fn display_data_port_reply(port: PortHandle) -> Vec<u8> {
    MessageBuilder::reply_to(GetRealtimeDisplayDataShmemPort::ID)
        .port(port, Disposition::CopySend)
        .build()
}

/// The reply to [`AcceleratorForDisplayNumber`]: that there is no accelerator.
///
/// - **Layout:** 52 bytes, complex: one null port (`COPY_SEND`), then the accelerator's id.
///
/// The id is the accelerator's own number, not the request's unit: for a framebuffer without a GPU both come from one
/// counter, so they are equal in every sample.
#[must_use]
pub fn accelerator_reply(id: AcceleratorId) -> Vec<u8> {
    MessageBuilder::reply_to(AcceleratorForDisplayNumber::ID)
        .port(PortHandle::NULL, Disposition::CopySend)
        .ndr()
        .value(id.0)
        .build()
}

/// The reply plist of [`CopyDisplayInfoDictionary`](crate::connection::CopyDisplayInfoDictionary): a dictionary with keys
/// and value types of the recorded one, for a display that is neither an AirPlay nor a virtual one.
///
/// Left out are the recorded keys that describe an IOKit display (its paths, flags and product names), `tinf` and `tovr`, which
/// are not understood, and `display-icon`.
#[must_use]
pub fn display_info_dictionary(
    display: DisplayId,
    uuid: DisplayUuid,
    pixel_size: PixelSize,
    vendor: VendorNumber,
    model: ModelNumber,
) -> Plist {
    let entries: Dictionary = [
        ("kCGDisplayID", Value::from(display.0)),
        ("kCGDisplayUUID", Value::from(uuid.to_string())),
        ("kCGDisplayPixelWidth", Value::from(pixel_size.width)),
        ("kCGDisplayPixelHeight", Value::from(pixel_size.height)),
        ("kCGDisplayIsAirPlay", Value::from(false)),
        ("kCGDisplayIsVirtualDevice", Value::from(false)),
        ("DisplayVendorID", Value::from(vendor.0)),
        ("DisplayProductID", Value::from(model.0)),
    ]
    .into_iter()
    .collect();
    Plist::write(&Value::from(entries))
}

/// The reply to [`GetKeyFocusProcess`]: the process that has the keyboard.
///
/// - **Layout:** 48 bytes: a status, the process serial number (high, low) and a one-byte boolean flag.
/// - **Samples:** 45. The flag is 1 in 41 and 0 in 4.
#[must_use]
pub fn key_focus_reply(psn: ProcessSerialNumber, has_focus: bool) -> Vec<u8> {
    ReplyMessage::encode(&WordsReply::<GetKeyFocusProcess, 3>::new([
        psn.high,
        psn.low,
        u32::from(has_focus),
    ]))
}

/// A boolean reply for the request `R`.
#[must_use]
pub fn bool_reply<R: RequestMessage>(value: bool) -> Vec<u8> {
    ReplyMessage::encode(&BoolReply::<R>::new(value))
}

/// An array reply for the request `R`.
#[must_use]
pub fn array_reply<R: ArrayRoutine>(array: R::Array) -> Vec<u8> {
    ReplyMessage::encode(&ArrayReply::<R>::new(array))
}
