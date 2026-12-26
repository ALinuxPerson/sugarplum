//! The requests about notifications.

mod helpers;
mod impls;

use sugarplum_models::ProcessSerialNumber;
use sugarplum_skylight_protocol_base::body::{InlineBytes, List};
use sugarplum_skylight_protocol_base::request;

use super::{GestureMask, NotifyKind, ProcessNotificationMask, SetNotificationsReply};
use crate::Word;
use helpers::{MAX_BROADCAST, MAX_KINDS};

request! {
    /// `SetProcessNotifyInterests` (29578): the notification kinds this client wants for its process.
    ///
    /// - **Request:** simple: NDR, one `u32` option, the count, then the kinds.
    /// - **Reply:** a status.
    /// - **Samples:** 192, each of 18 to 26 kinds. The option is 0 in 68 and 2 in 124, and is not understood.
    ///
    /// The kinds are Big Sur's numbers and not decoded.
    ///
    /// The recordings have no `rep` for it (the stub probably leaves through a tail jump), but the requests carry a
    /// reply port (remote disposition 0x12), the table gives it `max_reply_size` 36, and `_XSetProcessNotifyInterests`
    /// stores a return code and the NDR record in the reply on every path out and never returns `MIG_NO_REPLY`
    /// (0xfffffecf appears in no `_X` stub, only in `_CGXHandleMessage`).
    #[derive(Eq)]
    SetProcessNotifyInterests = 29578 -> () {
        /// Not understood: 0 or 2 in the recordings.
        option: Word,
        /// The kinds, in the order sent.
        kinds: Vec<NotifyKind> as List<MAX_KINDS>,
    }
}

request! {
    /// `SetConnectionNotifyInterests` (29579): the notification kinds this connection wants.
    ///
    /// - **Request:** simple: NDR, the count, then the kinds.
    /// - **Reply:** a status.
    /// - **Samples:** 688, each of 1 to 24 kinds, the same lists growing one kind at a time. The status is 0 in all
    ///   that were decoded.
    #[derive(Eq)]
    SetConnectionNotifyInterests = 29579 -> () {
        /// The kinds, in the order sent.
        kinds: Vec<NotifyKind> as List<MAX_KINDS>,
    }
}

request! {
    /// `SetGestureEventSubmask` (29451): which gesture events this connection wants, as a 64-bit mask.
    ///
    /// - **Request:** simple, 40 bytes: NDR and the mask as one little-endian `u64`.
    /// - **Reply:** none.
    /// - **Samples:** 954. The high word is 0, `0x20000000`, `0x60000000`, `0x60000001`, `0x68000001` or `0x68000081`,
    ///   and the low word 0 to `0x410120`.
    ///
    /// The mask is carried, not decoded.
    #[derive(Copy, Eq)]
    SetGestureEventSubmask = 29451 -> () {
        /// The submask.
        mask: GestureMask,
    }
}

request! {
    /// `SetNotifications` (29319): change the notification bits of this connection for one process.
    ///
    /// - **Request:** simple, 48 bytes: NDR, a process serial number, the bits to set and the bits to clear.
    /// - **Reply:** [`SetNotificationsReply`](super::SetNotificationsReply), with status -600 (`procNotFound`) for an
    ///   unknown process and -50 for a process of another connection.
    /// - **Samples:** 95, and all replies agree with the formula below.
    ///
    /// The stub computes `new = (set & 0x24d01e) | ((!clear | 0xffdb2fe1) & old)` over the connection's word
    /// (disassembly of `_XSetNotifications`) and replies with the new word. The word starts as `0x10`, which the first
    /// recorded reply shows (set `0xd000` gave `0xd010`). Each bit asks for the process notifications of one kind
    /// (`connection::event_stream::ProcessNotification::interest`), of which only the ones about the key focus
    /// are known.
    #[derive(Copy, Eq)]
    SetNotifications = 29319 -> SetNotificationsReply {
        /// The process.
        psn: ProcessSerialNumber,
        /// Bits to set, masked to the ones the stub allows.
        set: ProcessNotificationMask,
        /// Bits to clear.
        clear: ProcessNotificationMask,
    }
}

request! {
    /// `PackagesEnableConnectionWindowModificationNotifications` (29472): switch on notifications that a window of this
    /// connection was modified.
    ///
    /// - **Reply:** a boolean: whether the connection's modification time (a `double`) is still zero, which it is until a
    ///   window is modified.
    /// - **Samples:** 34, all with flag 1. The reply is true in all.
    ///
    /// The stub sets bit 1 of the connection's flag byte (at offset 32) to the request's flag.
    #[derive(Copy, Eq)]
    PackagesEnableConnectionWindowModificationNotifications = 29472 -> bool {
        /// The flag word: 1 in every recorded request.
        enable: Word,
    }
}

request! {
    /// `PackagesEnableConnectionOcclusionNotifications` (29470): switch on occlusion notifications for this connection.
    ///
    /// - **Reply:** a boolean: whether the connection's occlusion state word is nonzero, which it is not until a window is
    ///   occluded.
    /// - **Samples:** 68, all with flag 1. The reply is false in all.
    ///
    /// The stub sets bit 0 of the connection's flag byte to the request's flag.
    #[derive(Copy, Eq)]
    PackagesEnableConnectionOcclusionNotifications = 29470 -> bool {
        /// The flag word: 1 in every recorded request.
        enable: Word,
    }
}

request! {
    /// `PostBroadcastNotification` (29322): send a notification to every connection of the session.
    ///
    /// - **Reply:** none. The status is 1000 for a sender that is not the [universal owner](SetUniversalOwner) and for
    ///   a kind that is none of [`NotifyKind::BROADCASTS`].
    /// - **Samples:** 7 in `goal27-mig-dock`.
    #[derive(Eq)]
    PostBroadcastNotification = 29322 -> () {
        /// What it is about.
        kind: NotifyKind,
        /// What it carries, as sent: 4 bytes for 1200 and 1202, and 24 for 1201.
        payload: Vec<u8> as InlineBytes<MAX_BROADCAST>,
    }
}
