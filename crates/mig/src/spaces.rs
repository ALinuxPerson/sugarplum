//! The routines about Spaces and managed displays that Apple's SkyLight asks around windows and menus, and
//! `CopyWindowsWithOptionsAndTags`, which lists the windows of Spaces.
//!
//! Layouts are from the disassembly of the server stubs in SkyLight 20G1443 and agree with the Big Sur recordings. A
//! managed display is named by its UUID; all ones ([`DisplayUuid::MAIN`]) is the main display.
//!
//! `GetRevealedMenuBarBounds` and `SetActiveMenuBarDisplayIdentifier` are only in a fifth recording, `goal27-mig-menu3`, in
//! which Calculator's View menu is opened three times: their samples are from there.

use std::fmt;

use bitflags::bitflags;
use sugarplum_models::{
    ConnectionId, DesktopRect, DisplayUuid, HostTime, SpaceId, SpaceType, WindowId, WindowTags,
};
use zerocopy::IntoBytes;
use zerocopy::little_endian::F64;

use crate::body::{BodyReader, Codec, Field, LossyText, MAX_NAME, OutOfLineList};
use crate::macros::{calls, request};
use crate::message::{MessageBuilder, MigError};
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::ArrayRoutine;
use crate::window::{WordsReply, WordsRoutine};

request! {
    /// `SpaceCopyName` (29533, 22 samples): a Space's name. Reply: [`space_name_reply`], or status 1010 for a Space that does
    /// not exist.
    #[derive(Copy, Eq)]
    SpaceCopyName = 29533 {
        /// The Space: 1 in every sample.
        space: SpaceId,
    }
}

request! {
    /// `SpaceGetType` (29535, 33 samples): a Space's type. Reply: [`space_type_reply`], or status 1010 for a Space that does
    /// not exist.
    #[derive(Copy, Eq)]
    SpaceGetType = 29535 {
        /// The Space.
        space: SpaceId,
    }
}

request! {
    /// `ManagedDisplayGetCurrentSpace` (29558, 15 samples): the Space a display shows. Reply: [`current_space_reply`], or
    /// status 1001 for a display that does not exist.
    #[derive(Copy, Eq)]
    ManagedDisplayGetCurrentSpace = 29558 {
        /// The display: [`DisplayUuid::MAIN`] in every sample.
        display: DisplayUuid,
    }
}

request! {
    /// `ManagedDisplayCurrentSpaceAllowsWindow` (29573, 4 samples): whether a window can be shown in the Space a display shows.
    /// Reply: [`BoolReply`](crate::window::BoolReply), 1 in every sample, or status 1001 for a window that does not exist and
    /// 1000 for a display that does not.
    #[derive(Copy, Eq)]
    ManagedDisplayCurrentSpaceAllowsWindow = 29573 {
        /// The display: [`DisplayUuid::MAIN`] in every sample.
        display: DisplayUuid,
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `GetRevealedMenuBarBounds` (29568, 3 samples): where the menu bar of a Space is when it is shown. Reply:
    /// [`GetRevealedMenuBarBoundsReply`].
    #[derive(Copy, Eq)]
    GetRevealedMenuBarBounds = 29568 {
        /// The Space.
        space: SpaceId,
    }
}

/// A display as a client names it in text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisplayIdentifier {
    /// Its UUID, written as Apple writes one.
    Uuid(DisplayUuid),
    /// Any other text, as sent.
    Other(String),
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

request! {
    /// `SetActiveMenuBarDisplayIdentifier` (29567, 3 samples, 88 bytes, no reply port): make the display with the menu the
    /// user opened the active one, whose bar is not dimmed. The identifier is an inline string.
    #[derive(Eq)]
    SetActiveMenuBarDisplayIdentifier = 29567 {
        /// The display: [`DisplayUuid::MAIN`] in every sample.
        display: DisplayIdentifier as LossyText<MAX_NAME>,
        /// When it became active. The server ignores a request older than the last one it took.
        time: HostTime,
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

impl Field for WindowListOptions {
    fn from_word(word: u32) -> Self {
        Self::from_bits_retain(word)
    }
    fn word(self) -> u32 {
        self.bits()
    }
}

request! {
    /// `CopyWindowsWithOptionsAndTags` (29526, 50 samples): the windows of Spaces, front to back. Complex, one out-of-line
    /// array of `u64` Space ids whose number is in the body, with what is left of a size that is not a multiple of eight
    /// ignored. Reply: [`ArrayReply`](crate::session::ArrayReply) of `u32` window ids, whose count is the number of ids, or
    /// status 1001 if there are Space ids and none of them exists.
    #[derive(Eq)]
    CopyWindowsWithOptionsAndTags = 29526 {
        /// The connection whose windows to list, or 0 for everyone's.
        cid: ConnectionId,
        /// The Spaces, or none for every Space.
        spaces: Vec<SpaceId> as OutOfLineList,
        /// Which windows to list.
        options: WindowListOptions,
        /// Tags a listed window has any one of ([`WindowListOptions::ALL_SET`]: all of), or none for any window.
        set: WindowTags,
        /// Tags a listed window has none of ([`WindowListOptions::ANY_CLEAR`]: not all of), or none for any window.
        clear: WindowTags,
    }
}

calls! {
    /// A decoded routine about Spaces.
    SpaceCall {
        Name(SpaceCopyName),
        Type(SpaceGetType),
        Current(ManagedDisplayGetCurrentSpace),
        AllowsWindow(ManagedDisplayCurrentSpaceAllowsWindow),
        MenuBarBounds(GetRevealedMenuBarBounds),
        ActiveMenuBarDisplay(SetActiveMenuBarDisplayIdentifier),
        Windows(CopyWindowsWithOptionsAndTags),
    }
}

// The count is the number of `u32` ids: 0, 1 or 2 in the recorded replies.
impl ArrayRoutine for CopyWindowsWithOptionsAndTags {
    const BYTES_PER_COUNT: usize = size_of::<u32>();
}

impl WordsRoutine for SpaceGetType {
    const REPLY_WORDS: usize = 1;
}
impl WordsRoutine for ManagedDisplayGetCurrentSpace {
    const REPLY_WORDS: usize = 2;
}

/// The most bytes of a name in the reply to [`SpaceCopyName`], with its NUL.
const MAX_SPACE_NAME: usize = 0x400;

/// The reply to [`SpaceCopyName`]: a status of 0 and the name as an inline string, 48 bytes for the empty name every sample
/// has. A name too long for the server's buffer (0x400 bytes with the NUL) is cut.
#[must_use]
pub fn space_name_reply(name: &str) -> Vec<u8> {
    MessageBuilder::reply_to(SpaceCopyName::ID)
        .ndr()
        .value(sugarplum_models::ReturnCode::SUCCESS.0)
        .string(&name[..name.floor_char_boundary(MAX_SPACE_NAME - 1)])
        .build()
}

/// The reply to [`SpaceGetType`], 40 bytes: a status of 0 and the type.
#[must_use]
pub fn space_type_reply(kind: SpaceType) -> Vec<u8> {
    let kind = i32::from(kind).cast_unsigned();
    ReplyMessage::encode(&WordsReply::<SpaceGetType, 1>::new([kind]))
}

/// The reply to [`ManagedDisplayGetCurrentSpace`], 44 bytes: a status of 0 and the Space.
#[must_use]
pub fn current_space_reply(space: SpaceId) -> Vec<u8> {
    let words = [space.0 as u32, (space.0 >> 32) as u32];
    ReplyMessage::encode(&WordsReply::<ManagedDisplayGetCurrentSpace, 2>::new(words))
}

/// The reply to [`GetRevealedMenuBarBounds`], 68 bytes: a status that is always 0 and a rectangle of four `f64`s, which are
/// not aligned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetRevealedMenuBarBoundsReply {
    /// The bar, or `None` for a Space that does not exist: `CGRectNull`, whose origin is infinite and whose size is 0.
    pub bounds: Option<DesktopRect>,
}

impl ReplyMessage for GetRevealedMenuBarBoundsReply {
    type Request = GetRevealedMenuBarBounds;

    fn encode(&self) -> Vec<u8> {
        let rect = self
            .bounds
            .map_or([f64::INFINITY, f64::INFINITY, 0.0, 0.0], |bounds| {
                [
                    bounds.origin.x.into(),
                    bounds.origin.y.into(),
                    bounds.size.width.into(),
                    bounds.size.height.into(),
                ]
            });
        MessageBuilder::reply_to(GetRevealedMenuBarBounds::ID)
            .ndr()
            .value(sugarplum_models::ReturnCode::SUCCESS.0)
            .body(rect.map(F64::new).as_bytes())
            .build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::Message;

    /// The body of a reply after the NDR record and the status, which is 0.
    fn values(reply: &[u8]) -> Vec<u8> {
        let body = Message::parse(reply).unwrap().body;
        assert_eq!(body[8..12], [0; 4]);
        body[12..].to_vec()
    }

    #[test]
    fn the_space_replies_are_the_recorded_ones() {
        // Space 1 is a user Space, and the main display shows it.
        let user = space_type_reply(SpaceType::User);
        assert_eq!((user.len(), values(&user)), (40, vec![0; 4]));
        let current = current_space_reply(SpaceId(1));
        assert_eq!(current.len(), 44);
        assert_eq!(values(&current), [1, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_spaces_name_is_an_inline_string() {
        // The recorded reply, whose uninitialized bytes (the string's offset word and padding) are 0 here.
        let unnamed = space_name_reply("");
        assert_eq!(unnamed.len(), 48);
        assert_eq!(values(&unnamed), [0, 1, 0].map(u32::to_le_bytes).concat());
        let named = space_name_reply("Work");
        assert_eq!(named.len(), 52);
        assert_eq!(values(&named), *b"\0\0\0\0\x05\0\0\0Work\0\0\0\0");
        // 0x3ff bytes would end inside an `é`, so the name is cut before it.
        let long = space_name_reply(&"é".repeat(0x300));
        assert_eq!(values(&long)[4..8], 0x3ff_u32.to_le_bytes());
        assert_eq!(long.len(), 44 + 0x400);
    }

    #[test]
    fn a_displays_identifier_is_its_uuid_or_any_other_text() {
        let main = "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF";
        for (text, want) in [
            (main, DisplayIdentifier::Uuid(DisplayUuid::MAIN)),
            ("Main", DisplayIdentifier::Other("Main".into())),
            (
                &main.to_lowercase(),
                DisplayIdentifier::Other(main.to_lowercase()),
            ),
        ] {
            let identifier = DisplayIdentifier::from(text.to_string());
            assert_eq!(identifier, want);
            assert_eq!(identifier.to_string(), text);
        }
    }

    #[test]
    fn the_revealed_bar_is_four_unaligned_doubles() {
        let bar = DesktopRect::new(0, 0, 1280, 24);
        let reply = ReplyMessage::encode(&GetRevealedMenuBarBoundsReply { bounds: Some(bar) });
        assert_eq!(reply.len(), 68);
        // The recorded words: 1280.0 is 0x40940000_00000000 and 24.0 is 0x40380000_00000000.
        let words = [0, 0, 0, 0, 0, 0x4094_0000, 0, 0x4038_0000_u32];
        assert_eq!(values(&reply), words.map(u32::to_le_bytes).concat());
        let none = ReplyMessage::encode(&GetRevealedMenuBarBoundsReply { bounds: None });
        let words = [0, 0x7ff0_0000, 0, 0x7ff0_0000, 0, 0, 0, 0_u32];
        assert_eq!(values(&none), words.map(u32::to_le_bytes).concat());
    }

    #[test]
    fn a_window_list_names_its_spaces_out_of_line() {
        let request = CopyWindowsWithOptionsAndTags {
            cid: ConnectionId(7),
            spaces: vec![SpaceId(1), SpaceId(1 << 32)],
            options: WindowListOptions::from_bits_retain(0x2a2),
            set: WindowTags::bit(40),
            clear: WindowTags::default(),
        };
        let payload = request.encode();
        let message = Message::parse(&payload).unwrap();
        assert_eq!(message.header.size, 80);
        let ids = [1, 0, 0, 1_u32].map(u32::to_le_bytes).concat();
        assert_eq!(message.region(0), Some(&ids[..]));
        let body = [7, 2, 0x2a2, 0, 0x100, 0, 0_u32]
            .map(u32::to_le_bytes)
            .concat();
        assert_eq!(message.body[8..], body);
        assert_eq!(CopyWindowsWithOptionsAndTags::decode(&message), Ok(request));
    }
}
