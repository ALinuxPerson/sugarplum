//! The handshake request that is decoded by hand.

use sugarplum_models::MessageId;
use sugarplum_skylight_protocol_base::body::BodyReader;
use sugarplum_skylight_protocol_base::message::{Disposition, Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::routine::RequestMessage;
use zerocopy::little_endian::U32;

use super::NewConnectionPort;
use crate::ClientFlags;
use crate::replies::NewConnectionPortReply;

impl NewConnectionPort {
    /// The longest bundle identifier, with its NUL, that the stub takes: `cmp r14d, 0x400; ja` in `__XNewConnectionPort`.
    const MAX_BUNDLE: usize = 0x400;
}

impl RequestMessage for NewConnectionPort {
    /// The one request the relay treats specially: arriving on the session port, it makes the relay open
    /// a new socket and forward the request there instead of on its control socket. The reply decides
    /// whether the socket stays: if it names [`PortHandle::CONNECTION`](sugarplum_models::PortHandle::CONNECTION) the relay creates the connection
    /// port for that socket, otherwise it closes the socket.
    const ID: MessageId = MessageId(29800);
    type Reply = NewConnectionPortReply;

    /// The stub replies [`MigError::BadArguments`] for the wrong descriptor count, an array that is too
    /// long, a size that does not fit it, or no NUL in it, and [`MigError::TypeError`] for a port that
    /// is not a moved send right.
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let ([event_port], mut body) = BodyReader::with_ports(message)?;
        let bundle = body.string(Self::MAX_BUNDLE)?.to_lossy();
        let flags = ClientFlags(body.fixed::<[U32; 3]>()?.map(U32::get));
        body.finish()?;
        Ok(Self {
            event_port,
            bundle,
            flags,
        })
    }

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::request(Self::ID)
            .port(self.event_port, Disposition::MoveSend)
            .ndr()
            .string(&self.bundle)
            .fixed(&self.flags.0.map(U32::new))
            .build()
    }
}
