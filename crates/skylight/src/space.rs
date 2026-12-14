//! Client access to WindowServer's Spaces model.

pub use sugarplum_protocol::spaces::{
    Error, MANAGEMENT_MODE, ManagedDisplay, Request, SpaceRecord,
};

#[cfg(target_os = "macos")]
pub fn request<T>(request: Request) -> Result<T, Error>
where
    T: sugarplum_protocol::spaces::ReplyValue,
{
    let payload = sugarplum_protocol::spaces::encode(&request)?;
    let (status, bytes) = crate::runtime::request_spaces(&payload).ok_or(Error::Transport)?;
    status?;
    sugarplum_protocol::spaces::decode(&bytes)
}
