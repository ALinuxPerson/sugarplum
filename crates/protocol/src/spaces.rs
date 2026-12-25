//! Typed payloads carried by the Spaces request and reply frames.

pub use serde::de::DeserializeOwned as ReplyValue;
use serde::{Deserialize, Serialize};
use sugarplum_models::{
    DisplayUuid, SpaceId, SpaceLevel, SpaceMask, SpaceOwner, SpaceType, SpaceUuid, WindowId,
};

/// What `SLSGetSpaceManagementMode` reports.
pub const MANAGEMENT_MODE: u32 = 1;

/// The longest payload either side accepts.
pub const MAX_PAYLOAD_LEN: usize = 1024 * 1024;

/// Why a Spaces request failed. Success is zero on the wire.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum Error {
    /// The Space does not exist or cannot be used that way.
    #[error("unknown Space")]
    UnknownSpace,
    /// The display does not exist.
    #[error("unknown display")]
    UnknownDisplay,
    /// The value given is not of a usable type.
    #[error("invalid type")]
    InvalidType,
    /// The request or reply did not get through.
    #[error("WindowServer transport failed")]
    Transport,
}

impl From<i32> for Error {
    /// Read a nonzero wire status. Unknown statuses count as transport errors.
    fn from(status: i32) -> Self {
        match status {
            1 => Self::UnknownSpace,
            2 => Self::UnknownDisplay,
            3 => Self::InvalidType,
            _ => Self::Transport,
        }
    }
}

impl From<Error> for i32 {
    fn from(error: Error) -> Self {
        match error {
            Error::UnknownSpace => 1,
            Error::UnknownDisplay => 2,
            Error::InvalidType => 3,
            Error::Transport => 4,
        }
    }
}

/// A Spaces operation. Each variant names the `SLS` call family it serves.
#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    /// The managed display's layout.
    ManagedDisplay,
    /// The current Space.
    Current,
    /// Switch Spaces.
    SetCurrent {
        /// The display's identifier.
        display: DisplayUuid,
        /// The Space to show.
        space: SpaceId,
    },
    /// The display a Space is on.
    DisplayForSpace(SpaceId),
    /// A Space's type.
    Kind(SpaceId),
    /// Make a Space.
    Create(SpaceType),
    /// Destroy a Space.
    Destroy(SpaceId),
    /// The Spaces a mask selects.
    List(SpaceMask),
    /// The Spaces that hold any of the windows.
    ForWindows {
        /// Which kinds of Space to report.
        mask: SpaceMask,
        /// The windows.
        windows: Vec<WindowId>,
    },
    /// Put windows in Spaces.
    AddWindows {
        /// The windows.
        windows: Vec<WindowId>,
        /// The Spaces.
        spaces: Vec<SpaceId>,
    },
    /// Take windows out of Spaces.
    RemoveWindows {
        /// The windows.
        windows: Vec<WindowId>,
        /// The Spaces.
        spaces: Vec<SpaceId>,
    },
    /// Show or hide Spaces.
    SetShown {
        /// The Spaces.
        spaces: Vec<SpaceId>,
        /// Show rather than hide.
        shown: bool,
    },
    /// Set a Space's absolute level.
    SetLevel {
        /// The Space.
        space: SpaceId,
        /// The level.
        level: SpaceLevel,
    },
    /// A Space's absolute level.
    Level(SpaceId),
    /// Name a Space.
    SetName {
        /// The Space.
        space: SpaceId,
        /// The name, or `None` to clear it.
        name: Option<String>,
    },
    /// A Space's name.
    Name(SpaceId),
    /// A Space's owners.
    Owners(SpaceId),
    /// Replace a Space's owners.
    SetOwners {
        /// The Space.
        space: SpaceId,
        /// The owners.
        owners: Vec<SpaceOwner>,
    },
    /// Add an owner to a Space.
    AddOwner {
        /// The Space.
        space: SpaceId,
        /// The owner.
        owner: SpaceOwner,
    },
    /// Remove an owner from a Space.
    RemoveOwner {
        /// The Space.
        space: SpaceId,
        /// The owner.
        owner: SpaceOwner,
    },
}

/// A Space as the managed display layout lists it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SpaceRecord {
    /// Its ID.
    pub id: SpaceId,
    /// Its type.
    pub kind: SpaceType,
    /// Its UUID. The first user Space has none.
    pub uuid: Option<SpaceUuid>,
}

/// The layout of the managed display.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ManagedDisplay {
    /// The display's identifier.
    pub identifier: DisplayUuid,
    /// The Space on screen.
    pub current: SpaceRecord,
    /// The user and fullscreen Spaces.
    pub spaces: Vec<SpaceRecord>,
}

/// Serialize a payload.
///
/// # Errors
///
/// Returns [`Error::Transport`] if the value cannot be sent.
pub fn encode(value: &impl Serialize) -> Result<Vec<u8>, Error> {
    let bytes = serde_json::to_vec(value).map_err(|_| Error::Transport)?;
    if bytes.len() > MAX_PAYLOAD_LEN {
        return Err(Error::Transport);
    }
    Ok(bytes)
}

/// Deserialize a payload.
///
/// # Errors
///
/// Returns [`Error::Transport`] if the bytes are not such a value.
pub fn decode<T: ReplyValue>(bytes: &[u8]) -> Result<T, Error> {
    serde_json::from_slice(bytes).map_err(|_| Error::Transport)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::DisplayId;

    #[test]
    fn ids_and_types_stay_plain_numbers_in_json() {
        assert_eq!(
            encode(&Request::Create(SpaceType::System)).unwrap(),
            br#"{"Create":2}"#
        );
        let request = Request::AddWindows {
            windows: vec![WindowId(100)],
            spaces: vec![SpaceId(2)],
        };
        assert_eq!(
            encode(&request).unwrap(),
            br#"{"AddWindows":{"windows":[100],"spaces":[2]}}"#
        );
        // A mask is its number, with the bits that have no name.
        let mask = SpaceMask::from_bits_retain(0x0008_0007);
        assert_eq!(encode(&Request::List(mask)).unwrap(), br#"{"List":524295}"#);
        assert_eq!(decode(b"524295"), Ok(mask));
        let display = DisplayUuid::of(DisplayId::MAIN);
        assert_eq!(
            encode(&display).unwrap(),
            br#""a4da117b-2067-4430-8001-000000000001""#
        );
        assert_eq!(decode(&encode(&display).unwrap()), Ok(display));
        assert_eq!(
            decode::<DisplayUuid>(br#""Main""#).unwrap_err(),
            Error::Transport
        );
        assert_eq!(
            decode::<Request>(br#"{"Create":9}"#).unwrap_err(),
            Error::Transport
        );
    }
}
