//! Client access to WindowServer's Spaces model.

pub use sugarplum_protocol::spaces::{
    Error, MANAGEMENT_MODE, ManagedDisplay, Request, SpaceRecord,
};

#[cfg(target_os = "macos")]
impl crate::SkyLight {
    /// Ask WindowServer's Spaces model.
    ///
    /// # Errors
    /// The model's refusal, [`Error::Transport`] without a reply, or the error
    /// from encoding the request or decoding the reply.
    pub fn space_request<T>(&'static self, request: Request) -> Result<T, Error>
    where
        T: sugarplum_protocol::spaces::ReplyValue,
    {
        let payload = sugarplum_protocol::spaces::encode(&request)?;
        let (status, bytes) = self.request_spaces(&payload).ok_or(Error::Transport)?;
        status?;
        sugarplum_protocol::spaces::decode(&bytes)
    }
}
