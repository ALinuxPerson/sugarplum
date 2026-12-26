//! The requests about a connection's properties and its application.

use sugarplum_models::{ConnectionId, ProcessSerialNumber};
use sugarplum_skylight_protocol_base::body::{Name, OutOfLine};
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::request;

request! {
    /// `GetConnectionProperty` (29382): a connection property by name.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of the value as a binary plist,
    ///   empty if it is not set.
    /// - **Samples:** 11, all of `ConnectionDefaultSpace`, and the reply is empty in all. The connection id is the
    ///   sender's own in 3 of 3.
    #[derive(Eq)]
    GetConnectionProperty = 29382 -> ArrayReply<Self> {
        /// The connection.
        cid: ConnectionId,
        /// The key.
        name: String as Name,
    }
}

request! {
    /// `SetConnectionProperty` (29381): set a connection property.
    ///
    /// - **Request:** complex: the same layout as `SetWindowProperty` without the window. The key is an inline string,
    ///   then the byte count of the value, a one-object binary plist, out of line.
    /// - **Reply:** none.
    /// - **Samples:** 38, of `suspendResume` and `SetsCursorInBackground`.
    ///
    /// The plist is kept as sent.
    #[derive(Eq)]
    SetConnectionProperty = 29381 -> () {
        /// The connection: the sender's own id in 9 of 9.
        cid: ConnectionId,
        /// The key.
        key: String as Name,
        /// The value.
        plist: Plist as OutOfLine,
    }
}

request! {
    /// `SetAuxConn` (29351): say that another connection belongs to the sender's application, such as the second one
    /// that Dock opens.
    ///
    /// - **Reply:** none. The status is -600 for a process with no application, 1002 for a connection that does not
    ///   exist or a process that is not the sender's, and 1010 if the connection belongs to another application.
    /// - **Samples:** 12, and 7 in `goal27-mig-dock`.
    #[derive(Copy, Eq)]
    SetAuxConn = 29351 -> () {
        /// The sender's process serial number.
        psn: ProcessSerialNumber,
        /// The other connection.
        cid: ConnectionId,
    }
}
