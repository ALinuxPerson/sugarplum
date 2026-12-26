//! The routines about Spaces and managed displays that Apple's SkyLight asks around windows and menus, and
//! `CopyWindowsWithOptionsAndTags`, which lists the windows of Spaces.
//!
//! Layouts are from the disassembly of the server stubs in SkyLight 20G1443 and agree with the Big Sur recordings. A
//! managed display is named by its UUID; all ones ([`DisplayUuid::MAIN`]) is the main display.
//!
//! `GetRevealedMenuBarBounds` and `SetActiveMenuBarDisplayIdentifier` are only in a fifth recording, `goal27-mig-menu3`, in
//! which Calculator's View menu is opened three times: their samples are from there. `ManagedDisplaySetRoleWindow` is in no
//! recording.

mod replies;
mod requests;

use std::fmt;

use bitflags::bitflags;
use sugarplum_models::{DisplayUuid, Pid, SpaceType};

use crate::body::{BodyReader, Codec, LossyText};
use crate::macros::wire;
use crate::message::{MessageBuilder, MigError};

pub use replies::*;
pub use requests::*;

/// A display as a client names it in text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisplayIdentifier {
    /// Its UUID, written as Apple writes one.
    Uuid(DisplayUuid),
    /// Any other text, as sent.
    Other(String),
}

impl DisplayIdentifier {
    /// The display that Apple's server finds by it. `Main` and a UUID of zeros are the main display, and `None` is a text that
    /// names none.
    #[must_use]
    pub fn uuid(&self) -> Option<DisplayUuid> {
        let uuid = match self {
            Self::Uuid(uuid) => *uuid,
            Self::Other(text) if text == "Main" => DisplayUuid::MAIN,
            Self::Other(text) => text.parse().ok()?,
        };
        Some(if uuid.into_bytes() == [0; 16] {
            DisplayUuid::MAIN
        } else {
            uuid
        })
    }
}

impl From<String> for DisplayIdentifier {
    /// A UUID in another form, such as in lower case, is [`Other`](Self::Other), so that every text is written back as it was.
    fn from(text: String) -> Self {
        match text.parse::<DisplayUuid>() {
            Ok(uuid) if uuid.to_string() == text => Self::Uuid(uuid),
            _ => Self::Other(text),
        }
    }
}

impl fmt::Display for DisplayIdentifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Uuid(uuid) => uuid.fmt(f),
            Self::Other(text) => f.write_str(text),
        }
    }
}

impl<const MAX: usize> Codec<DisplayIdentifier> for LossyText<MAX> {
    fn read(body: &mut BodyReader<'_>) -> Result<DisplayIdentifier, MigError> {
        <Self as Codec<String>>::read(body).map(DisplayIdentifier::from)
    }
    fn write(value: &DisplayIdentifier, message: MessageBuilder) -> MessageBuilder {
        message.string(&value.to_string())
    }
}

bitflags! {
    /// Which windows [`CopyWindowsWithOptionsAndTags`] lists. The names are ours; the meanings are read from the server's
    /// binary. The samples have `0x2a2` and `0x282`.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct WindowListOptions: u32 {
        /// Also list windows that are not ordered in.
        const ORDERED_OUT = 0x1;
        /// Also list sticky windows, which are in every Space.
        const STICKY = 0x2;
        /// Adds one more kind of window that is not ordered in, which is not understood.
        const UNDECODED_ORDERED_OUT = 0x4;
        /// Also list the parent of a window with tag bit 7.
        const PARENTS = 0x8;
        /// Also list windows with tag bit 36.
        const TAG_36 = 0x10;
        /// Also list the windows at the desktop icons' level, whatever the other options and the tags are.
        const DESKTOP_ICONS = 0x20;
        /// Only list windows the connection holds a first kind of right on. A connection holds every right on its own
        /// windows and none on others, unless it was given one.
        const RIGHT_40 = 0x40;
        /// Only list windows the connection holds a second kind of right on.
        const RIGHT_80 = 0x80;
        /// Only list windows the connection holds a third kind of right on.
        const RIGHT_100 = 0x100;
        /// Also list ordered-in windows with tag bit 44.
        const TAG_44 = 0x200;
        /// A window needs all of the tags that must be set, instead of any one.
        const ALL_SET = 0x400;
        /// A window needs any one of the tags that must be clear, instead of all.
        const ANY_CLEAR = 0x800;
        /// Windows with tag bit 49 are listed whatever connection owns them.
        const TAG_49_OF_ANYONE = 0x8000_0000;
        /// The three rights.
        const RIGHTS = Self::RIGHT_40.bits() | Self::RIGHT_80.bits() | Self::RIGHT_100.bits();
    }
}

wire!(bitflags Field: WindowListOptions);

bitflags! {
    /// How [`SpaceCreate`] makes a Space. The name is ours; the meaning is read from the server's binary.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct SpaceCreateOptions: u32 {
        /// The Space is the connection's and goes with it.
        const CONNECTION = 0x1;
    }
}

wire!(bitflags Field: SpaceCreateOptions);

/// The type a [`SpaceCreate`] asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewSpaceType {
    /// A type that is known.
    Known(SpaceType),
    /// A number that is none.
    Other(i32),
}

impl From<i32> for NewSpaceType {
    fn from(number: i32) -> Self {
        SpaceType::try_from(number).map_or(Self::Other(number), Self::Known)
    }
}

/// The Space a [`SpaceCreate`] asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSpace {
    /// Its type (`type`).
    pub kind: NewSpaceType,
    /// What the client calls it (`uuid`), or empty: a plain name such as `dock` in every sample, and no UUID.
    pub identifier: String,
    /// The processes it is for (`pid`): Notification Center names its own, and Dock none.
    pub pids: Vec<Pid>,
}

#[cfg(test)]
mod tests;
