//! The relay envelope: how Big Sur's Mach messages travel on the socket between the Mach relay (a process
//! inside Darling that owns the real ports) and WindowServer.
//!
//! A request or reply is a frame ([`ClientMessage::MachRequest`](crate::ClientMessage::MachRequest),
//! [`ServerMessage::MachReply`](crate::ServerMessage::MachReply)) followed by a payload: the Mach message
//! from its header to the end of its body, then a blob with the contents of its out-of-line regions. The
//! relay has turned each port right into a [`PortHandle`](sugarplum_models::PortHandle) and each
//! out-of-line region into an offset in the blob. What the message means, and its layout, is in
//! `sugarplum-mig`.
//!
//! A request's frame carries the kind of port it arrived on, the `msgh_id`, the payload's length, the
//! sender's pid (the frame header's pid) and a token (the header's sequence number): nonzero when the message
//! had a reply port, and then the reply must carry it. A reply may name
//! [`PortHandle::SESSION`](sugarplum_models::PortHandle::SESSION) and
//! [`PortHandle::CONNECTION`](sugarplum_models::PortHandle::CONNECTION) for the relay's own ports.

/// The longest payload of a Mach request or reply. Other messages keep
/// [`spaces::MAX_PAYLOAD_LEN`](crate::spaces::MAX_PAYLOAD_LEN).
pub const MAX_PAYLOAD_LEN: usize = 16 * 1024 * 1024;
