//! Client access to WindowServer's Spaces model.

pub use a4d_base::spaces::{
    Error, MANAGEMENT_MODE, ManagedDisplay, Request, SpaceRecord, TYPE_SYSTEM,
};

#[cfg(target_os = "macos")]
pub fn request<T>(request: Request) -> Result<T, Error>
where
    T: a4d_base::spaces::ReplyValue,
{
    let payload = a4d_base::spaces::encode(&request)?;
    let (reply, bytes) = crate::runtime::request_spaces(&payload).ok_or(Error::Transport)?;
    if reply.arg0 != 0 {
        return Err(Error::from_status(reply.arg0));
    }
    a4d_base::spaces::decode(&bytes)
}
