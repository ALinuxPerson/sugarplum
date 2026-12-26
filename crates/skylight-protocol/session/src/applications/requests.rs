//! The requests about applications.

use sugarplum_models::{Pid, ProcessSerialNumber};
use sugarplum_skylight_protocol_base::body::{LossyText, MAX_NAME};
use sugarplum_skylight_protocol_base::request;

use super::{EventAppUnresponsiveStatusReply, GetNextToFrontProcessReply};
use crate::Word;

request! {
    /// `CreateApplication` (29483): the client registers its process with the server.
    ///
    /// - **Request:** simple: NDR; a process serial number (the low word is the number later calls use); three words
    ///   that are not understood; the client's pid (the stub compares it with the connection's); the application's name
    ///   as an inline string; and three trailing words that are not understood.
    /// - **Reply:** a status.
    /// - **Samples:** 34. The words before the pid are `0x186a6`, `0x2030` and 3 in all. In the 9 decoded in full, the
    ///   high word of the serial number and the string's offset word are 0, the trailing words are 0, 0 and `0x10`, and
    ///   the status is 0.
    #[derive(Eq)]
    CreateApplication = 29483 -> () {
        /// The number the client chose.
        psn: ProcessSerialNumber,
        /// The three recorded constants before the pid.
        constants: [Word; 3],
        /// The client's pid.
        pid: Pid,
        /// The name, as the client sends it.
        name: String as LossyText<MAX_NAME>,
        /// The three trailing words.
        trailer: [Word; 3],
    }
}

request! {
    /// `SetFrontProcess` (29318): make a process the front one.
    ///
    /// - **Request:** simple, 48 bytes: NDR, the process serial number (`CreateApplication`'s), a flags word and a
    ///   signed word that the stub passes to `_CPXSetFrontProcess` as the window number.
    /// - **Reply:** a status. Our server answers an unknown process number with -600 (`procNotFound`), which no
    ///   recording shows.
    /// - **Samples:** 10. The flags, the window number and the status are 0 in all.
    #[derive(Copy, Eq)]
    SetFrontProcess = 29318 -> () {
        /// The process.
        psn: ProcessSerialNumber,
        /// Options: the `_SLPSSetFrontProcessWithOptions` option bits, 0 in the recordings.
        options: Word,
        /// The window number, 0 in the recordings.
        window: Word,
    }
}

request! {
    /// `GetNextToFrontProcess` (29349): the app that comes to the front if the front one leaves.
    ///
    /// - **Reply:** [`GetNextToFrontProcessReply`](super::GetNextToFrontProcessReply).
    /// - **Samples:** none; the layout is from the stub.
    GetNextToFrontProcess = 29349 -> GetNextToFrontProcessReply
}

request! {
    /// `EventAppUnresponsiveStatus` (29407): whether an app has stopped taking its events, and for how long.
    ///
    /// - **Reply:** [`EventAppUnresponsiveStatusReply`](super::EventAppUnresponsiveStatusReply), or status 1001 for a
    ///   process with no application.
    /// - **Samples:** 34, and 24 in `goal27-mig-dock`. loginwindow gets status 1001 in the 34 and in 20 of the others:
    ///   it asks about each process just before that one's [`CreateApplication`].
    #[derive(Copy, Eq)]
    EventAppUnresponsiveStatus = 29407 -> EventAppUnresponsiveStatusReply {
        /// The process.
        psn: ProcessSerialNumber,
    }
}

request! {
    /// `SetUniversalOwner` (29201): make this connection the session's universal owner, which has every right on every
    /// window and is the only one that may send a [`PostBroadcastNotification`].
    ///
    /// - **Reply:** a status: 1002 for a process without the entitlement and 1000 while another connection is the
    ///   universal owner.
    /// - **Samples:** 2 in `goal27-mig-dock`. Dock is the universal owner.
    SetUniversalOwner = 29201 -> ()
}
