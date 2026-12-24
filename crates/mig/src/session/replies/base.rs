//! What the session replies are built with, and the recorded data some of them carry.

use sugarplum_models::{MessageId, ReturnCode};
use zerocopy::little_endian::I32;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use crate::message::{MessageBuilder, NdrRecord};
use crate::routine::RequestMessage;

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct BoolBody {
    ndr: NdrRecord,
    ret_code: I32,
    value: u8,
    pad: [u8; 3],
}

const _: () = assert!(size_of::<BoolBody>() == 16);

/// A reply that holds a status and one boolean (40 bytes).
pub(super) fn bool_reply(request: MessageId, value: bool) -> Vec<u8> {
    let body = BoolBody {
        ndr: NdrRecord::LITTLE_ENDIAN,
        ret_code: ReturnCode::SUCCESS.0.into(),
        value: u8::from(value),
        pad: [0; 3],
    };
    MessageBuilder::reply_to(request).fixed(&body).build()
}

/// The reply of a connection notification switch.
macro_rules! switch_reply {
    ($reply:ident for $request:ident) => {
        /// The reply: a status and a boolean (40 bytes), as described on the request.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $reply {
            /// The boolean.
            pub value: bool,
        }

        impl ReplyMessage for $reply {
            type Request = $request;

            fn encode(&self) -> Vec<u8> {
                bool_reply($request::ID, self.value)
            }
        }
    };
}

pub(super) use switch_reply;

/// A routine whose reply is an out-of-line array and a count ([`ArrayReply`](crate::session::ArrayReply)). Big Sur counts bytes in some of these
/// replies and elements in others, so each routine states its own unit.
pub trait ArrayRoutine: RequestMessage {
    /// How many bytes of the array one unit of the reply's count stands for: 1 where the count is the byte length, the size
    /// of an element where it is the number of elements.
    const BYTES_PER_COUNT: usize;
}

/// The serialized display system state of the Big Sur reference VM (one 1280x800 display with nine modes), as
/// `GetDisplaySystemState` answered it: 2534 bytes, identical in all 23 recorded replies whose region the dump kept (`rool` records of the
/// four recordings). It is a C++ archive of `CGSDisplaySystemState` written field by field without alignment, which
/// SkyLight's `get_current_display_system_state` decodes: a `u32`, the 64-bit seed (8 here, at byte 4), four `u32`s, a
/// display count at 0x20 and then the displays with their mode lists. Only the seed is understood well enough to
/// change; everything else is a recorded constant, which describes the reference VM's display and no other.
pub const RECORDED_DISPLAY_SYSTEM_STATE: &[u8] =
    include_bytes!("../../recorded/display-system-state.bin");

/// The byte offset of the seed in [`RECORDED_DISPLAY_SYSTEM_STATE`]: the state's `seed` field, which the client sends
/// back as its cached seed (the request's two words) and the server compares.
pub const DISPLAY_STATE_SEED_OFFSET: usize = 4;

/// The serialized state with `seed` in place of the recorded one.
#[must_use]
pub fn display_system_state(seed: u64) -> Vec<u8> {
    let mut state = RECORDED_DISPLAY_SYSTEM_STATE.to_vec();
    state[DISPLAY_STATE_SEED_OFFSET..DISPLAY_STATE_SEED_OFFSET + 8]
        .copy_from_slice(&seed.to_le_bytes());
    state
}

/// The input devices of the Big Sur reference VM as `GetDevices` answered it: a binary plist of 827 bytes, the reply to all
/// 11 requests (identical in the 6 whose region the dump kept), with `SLKeyboardDeviceIDs`, `SLMouseDeviceIDs`, `SLDefaultKeyboardID` and a
/// `SLDeviceDictionaries` entry per device (product, vendor, usage pairs). Recorded constant: it names a QEMU
/// keyboard and tablet.
pub const RECORDED_DEVICES: &[u8] = include_bytes!("../../recorded/devices.plist");
