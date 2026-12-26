//! The requests about the session's description.

use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::request;

request! {
    /// `CopySessionClientDictionary` (29016): the session's description for a client.
    ///
    /// - **Request:** service port. Three words: the client's audit session id, its user id and a 0 that is not
    ///   understood.
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a binary plist, see
    ///   [`session_dictionary`](super::session_dictionary).
    /// - **Samples:** 20. The words are (100006, 501, 0) in all.
    #[derive(Copy)]
    CopySessionClientDictionary = 29016 -> ArrayReply<Self> {
        /// The client's audit session id.
        audit_session: u32,
        /// The client's user id.
        uid: u32,
        /// Not understood: 0.
        zero: u32,
    }
}
