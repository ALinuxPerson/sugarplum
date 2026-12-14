//! Typed payloads carried by the Spaces IPC request and reply frames.

pub use serde::de::DeserializeOwned as ReplyValue;
use serde::{Deserialize, Serialize};

pub const MANAGEMENT_MODE: u32 = 1;
pub const USER_SPACE_ID: u64 = 1;
pub const TYPE_USER: i32 = 0;
pub const TYPE_SYSTEM: i32 = 2;
pub const TYPE_FULLSCREEN: i32 = 4;
pub const MAX_PAYLOAD_LEN: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum Error {
    UnknownSpace = 1,
    UnknownDisplay = 2,
    InvalidType = 3,
    Transport = 4,
}

impl Error {
    pub fn from_status(status: i32) -> Self {
        match status {
            1 => Self::UnknownSpace,
            2 => Self::UnknownDisplay,
            3 => Self::InvalidType,
            _ => Self::Transport,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    ManagedDisplay,
    Current,
    SetCurrent { display: String, space: u64 },
    DisplayForSpace(u64),
    Kind(u64),
    Create(i32),
    Destroy(u64),
    List(u32),
    ForWindows { mask: u32, windows: Vec<u32> },
    AddWindows { windows: Vec<u32>, spaces: Vec<u64> },
    RemoveWindows { windows: Vec<u32>, spaces: Vec<u64> },
    SetShown { spaces: Vec<u64>, shown: bool },
    SetLevel { space: u64, level: i32 },
    Level(u64),
    SetName { space: u64, name: Option<String> },
    Name(u64),
    Owners(u64),
    SetOwners { space: u64, owners: Vec<u32> },
    AddOwner { space: u64, owner: u32 },
    RemoveOwner { space: u64, owner: u32 },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SpaceRecord {
    pub id: u64,
    pub kind: i32,
    pub uuid: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ManagedDisplay {
    pub identifier: String,
    pub current: SpaceRecord,
    pub spaces: Vec<SpaceRecord>,
}

pub fn encode(value: &impl Serialize) -> Result<Vec<u8>, Error> {
    let bytes = serde_json::to_vec(value).map_err(|_| Error::Transport)?;
    if bytes.len() > MAX_PAYLOAD_LEN {
        return Err(Error::Transport);
    }
    Ok(bytes)
}

pub fn decode<T: ReplyValue>(bytes: &[u8]) -> Result<T, Error> {
    serde_json::from_slice(bytes).map_err(|_| Error::Transport)
}

/// The UUID shared by display queries and the managed Spaces layout.
pub fn display_uuid_bytes(display: u32) -> [u8; 16] {
    [
        0xa4,
        0xda,
        0x11,
        0x7b,
        0x20,
        0x67,
        0x44,
        0x30,
        0x80,
        0x01,
        0,
        0,
        0,
        0,
        0,
        display as u8,
    ]
}

/// The uppercase 8-4-4-4-12 form of a UUID.
pub fn format_uuid(bytes: [u8; 16]) -> String {
    let mut text = String::with_capacity(36);
    for (index, byte) in bytes.iter().enumerate() {
        if [4, 6, 8, 10].contains(&index) {
            text.push('-');
        }
        text.push_str(&format!("{byte:02X}"));
    }
    text
}
