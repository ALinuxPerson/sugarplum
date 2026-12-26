//! What a stub takes and which errors it answers for a request that passes the table's size check but is wrong inside, read
//! from the disassembly of the stubs named below in Big Sur's SkyLight (`20G1443`):
//!
//! - The requests with descriptors, `RegisterColorSpace`, `WindowSetShadowProperties`, `SetWindowOpaqueShape`,
//!   `SetWindowEventShape`, `SetWindowCornerMask`, `SetBackgroundEventMaskAndShape`, `SetKeyTranslationTable`, `ShapeWindow`,
//!   `CreateWindow`, `FlushRegion`, `CopySpacesForWindows`, `CopyWindowsWithOptionsAndTags`,
//!   `SetPressureConfigurationOverride`, `TrackingRegionSetForceConfig`, `TransactionCommitAsync`, `AddStructuralRegionOfType`, `StructuralRegionSetShape`,
//!   `SetWindowProperty`, `SetConnectionProperty`, `RegisterCursorImages`, `SetMenuBars`, `SpaceCreate`, `SetPreferencesForWorkspaces`, `ShowSpaces`,
//!   `AddWindowsToSpaces`, `ReenableUpdateForConnectionSync` and `NewConnectionPort`,
//!   in this order:
//!   1. A message that is not complex, has another number of descriptors than the routine or has the wrong size is
//!      `MIG_BAD_ARGUMENTS`.
//!   2. A descriptor that is not out-of-line, or for the last two not a port sent with `MOVE_SEND`, is `MIG_TYPE_ERROR`.
//!   3. An out-of-line region whose size is not the body's count is `MIG_TYPE_ERROR`. `CopySpacesForWindows` counts windows of
//!      four bytes and ignores what is left of a size that is not a multiple of four, and `CopyWindowsWithOptionsAndTags`
//!      does the same with Spaces of eight. `ShowSpaces` and `AddWindowsToSpaces` count like these two.
//! - `TransactionCommitAsync`, after those: the list of operations is in the message or out of line, and one that is in both
//!   or neither is status 1001. In the message it is at most `0x4000` bytes, else `MIG_BAD_ARGUMENTS`.
//! - `CreateWindow`, after those: a backing type outside 2, 3 and 5 is status 1001; a null or zero-size region, or one that
//!   `CGSCreateRegionFromData` refuses, is status 1000. The 12-byte empty region is a region: Calculator sends it in 16 of 22
//!   `CreateWindow` samples and gets a window.
//! - The requests with an inline string, `SetWindowProperty`, `DeleteWindowProperty`, `SetWindowRegionInline`,
//!   `DeleteWindowRegion`, `GetConnectionProperty`, `SetConnectionProperty`, `IsCursorRegistered`, `SetRegisteredCursor`,
//!   `SetActiveMenuBarDisplayIdentifier`, `ManagedDisplaySetRoleWindow`, `GetMenuBarUsesRTLLayoutOnDisplayLegacy`, `CreateApplication` and `NewConnectionPort`: the message is exactly as long as its fields with the string padded to four,
//!   the string has a NUL and is at most `0x80` bytes with it (`NewConnectionPort`: `0x400`), else `MIG_BAD_ARGUMENTS`. It
//!   ends at the first NUL, and the offset word before its count is not read.
//! - `SetWindowRegionInline`: the inline region is at most `0x4000` bytes, else `MIG_BAD_ARGUMENTS`.
//! - `SetWindowListTags`, `SetProcessNotifyInterests` and `SetConnectionNotifyInterests`: the count is at most `0x400` and
//!   the message is exactly as long as it says, else `MIG_BAD_ARGUMENTS`. No windows, or no kinds, is a valid request.
//!   `GetSymbolicHotKeyValuesAndStates` is the same with at most `0x100` hot keys.

use euclid::{point2, size2};
use sugarplum_models::{
    BackingType, MessageId, PortHandle, PortKind, SpaceId, WindowId, WindowLocal, WindowTags,
};
use sugarplum_skylight_protocol::backing::FlushRegion;
use sugarplum_skylight_protocol::connection::{
    AddStructuralRegionOfType, ConnectionCall, CopySpacesForWindows, GetConnectionProperty,
    GetSymbolicHotKeyValuesAndStates, IsCursorRegistered, ReenableUpdateForConnectionSync,
    RegisterColorSpace, RegisterCursorImages, SetBackgroundEventMaskAndShape,
    SetConnectionProperty, SetKeyTranslationTable, SetPressureConfigurationOverride,
    SetRegisteredCursor, StructuralRegionSetShape, TrackingRegionSetForceConfig,
};
use sugarplum_skylight_protocol::formats::region::{Region, Unestablished};
use sugarplum_skylight_protocol::handshake::NewConnectionPort;
use sugarplum_skylight_protocol::menu_bar::SetMenuBars;
use sugarplum_skylight_protocol::message::{Disposition, Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol::request::{Call, Rejection, decode};
use sugarplum_skylight_protocol::routine::{RequestMessage, RequestSize, routine_by_id};
use sugarplum_skylight_protocol::session::{
    CreateApplication, SetConnectionNotifyInterests, SetProcessNotifyInterests,
};
use sugarplum_skylight_protocol::spaces::{
    AddWindowsToSpaces, CopyWindowsWithOptionsAndTags, ManagedDisplaySetRoleWindow,
    SetActiveMenuBarDisplayIdentifier, SetPreferencesForWorkspaces, ShowSpaces, SpaceCall,
    SpaceCreate,
};
use sugarplum_skylight_protocol::status_bar::{
    GetMenuBarUsesRTLLayoutOnDisplayLegacy, StatusBarCall,
};
use sugarplum_skylight_protocol::transaction::{MAX_INLINE_LIST, TransactionCommitAsync};
use sugarplum_skylight_protocol::window::{
    CreateWindow, DeleteWindowProperty, DeleteWindowRegion, SetWindowCornerMask,
    SetWindowEventShape, SetWindowListTags, SetWindowOpaqueShape, SetWindowProperty,
    SetWindowRegionInline, ShapeWindow, WindowCall, WindowSetShadowProperties,
};

fn create(shape: Region<Unestablished>) -> Vec<u8> {
    CreateWindow {
        backing: BackingType::Other(5),
        shape,
        flags: 0,
        tags: WindowTags::default(),
        extra: 0,
    }
    .encode()
}

fn refused(payload: &[u8]) -> MigError {
    refused_on(PortKind::Connection, payload)
}

fn refused_on(port: PortKind, payload: &[u8]) -> MigError {
    let id = Message::parse(payload).unwrap().header.id;
    match decode(port, id, payload) {
        Err(Rejection::Arguments { error, .. }) => error,
        other => panic!("expected the routine's own error, got {other:?}"),
    }
}

fn box_region() -> Region<Unestablished> {
    Region::from_box(euclid::Box2D::from_origin_and_size(
        point2(0, 0),
        size2(1, 1),
    ))
}

/// Where the body starts in a message with descriptors.
fn body_at(payload: &[u8]) -> usize {
    Message::parse(payload).unwrap().body.as_ptr() as usize - payload.as_ptr() as usize
}

#[test]
fn a_create_window_that_the_stub_accepts_is_decoded() {
    let empty = Region::from_box(euclid::Box2D::<i32, Unestablished>::zero());
    for shape in [box_region(), empty] {
        let payload = create(shape);
        let id = Message::parse(&payload).unwrap().header.id;
        assert!(decode(PortKind::Connection, id, &payload).is_ok());
    }
}

#[test]
fn create_window_refuses_with_the_stubs_errors() {
    // A backing type outside 2, 3 and 5: status 1001, whatever else is wrong.
    let mut bad_backing = create(box_region());
    let at = body_at(&bad_backing) + 8;
    bad_backing[at..at + 4].copy_from_slice(&4u32.to_le_bytes());
    assert_eq!(refused(&bad_backing), MigError::CgIllegalArgument);
    // A zero-size region: status 1000.
    assert_eq!(refused(&create(Region::default())), MigError::CgFailure);
    // Region bytes that are not a region: status 1000.
    let mut garbage = create(box_region());
    let blob = garbage.len() - 28;
    garbage[blob..blob + 4].copy_from_slice(&1u32.to_le_bytes());
    assert_eq!(refused(&garbage), MigError::CgFailure);
    // A descriptor whose size is not the body's count: MIG_TYPE_ERROR.
    let mut resized = create(box_region());
    resized[40..44].copy_from_slice(&8u32.to_le_bytes());
    assert_eq!(refused(&resized), MigError::TypeError);
    // A descriptor that is a port: MIG_TYPE_ERROR.
    let port = MessageBuilder::request(CreateWindow::ID)
        .port(PortHandle(3), Disposition::MoveSend)
        .body(&[0; 36])
        .build();
    assert_eq!(refused(&port), MigError::TypeError);
}

#[test]
fn shape_window_and_new_connection_port_refuse_with_type_errors() {
    let shape = Region::from_box(euclid::Box2D::from_origin_and_size(
        point2(0, 0),
        size2(232, 321),
    ));
    let mut resized = ShapeWindow {
        wid: WindowId(1),
        shape,
        mode: 1,
        flag: false,
    }
    .encode();
    resized[40..44].copy_from_slice(&4u32.to_le_bytes());
    assert_eq!(refused(&resized), MigError::TypeError);
    // `NewConnectionPort` with an out-of-line region where the port goes.
    let not_a_port = MessageBuilder::request(NewConnectionPort::ID)
        .region(b"abcd")
        .body(&[0; 8 + 4 + 4 + 12])
        .build();
    assert_eq!(
        refused_on(PortKind::Session, &not_a_port),
        MigError::TypeError
    );
}

/// A request with an inline string, as the fields around the string. Everything is written as bytes here, so that a
/// request can be malformed.
#[derive(Clone, Copy)]
struct Named {
    routine: &'static str,
    id: MessageId,
    port: PortKind,
    descriptor: Option<Kind>,
    /// The fields between the NDR record and the string.
    before: &'static [u32],
    /// The fields after the string.
    after: &'static [u32],
}

/// A descriptor of a request: a moved send right, or [`VALUE`] out of line.
#[derive(Clone, Copy)]
enum Kind {
    Port,
    Region,
}

/// The out-of-line value of the two requests that set a property.
const VALUE: &[u8; 4] = b"abcd";
const VALUE_SIZE: u32 = VALUE.len() as u32;

/// The words of the encoded empty region.
const EMPTY_REGION: [u32; 3] = [0x8000_0000, 2, 0x7fff_ffff];

/// Every typed request with an inline string.
const NAMED: [Named; 13] = {
    const fn plain(routine: &'static str, id: MessageId, before: &'static [u32]) -> Named {
        Named {
            routine,
            id,
            port: PortKind::Connection,
            descriptor: None,
            before,
            after: &[],
        }
    }
    const fn property(routine: &'static str, id: MessageId) -> Named {
        Named {
            descriptor: Some(Kind::Region),
            after: &[VALUE_SIZE],
            ..plain(routine, id, &[7])
        }
    }
    [
        property("SetWindowProperty", SetWindowProperty::ID),
        property("SetConnectionProperty", SetConnectionProperty::ID),
        plain("DeleteWindowProperty", DeleteWindowProperty::ID, &[7]),
        Named {
            after: &[12, EMPTY_REGION[0], EMPTY_REGION[1], EMPTY_REGION[2]],
            ..plain("SetWindowRegionInline", SetWindowRegionInline::ID, &[7])
        },
        plain("DeleteWindowRegion", DeleteWindowRegion::ID, &[7]),
        plain("GetConnectionProperty", GetConnectionProperty::ID, &[7]),
        plain("IsCursorRegistered", IsCursorRegistered::ID, &[]),
        plain("SetRegisteredCursor", SetRegisteredCursor::ID, &[]),
        Named {
            after: &[0, 0],
            ..plain(
                "SetActiveMenuBarDisplayIdentifier",
                SetActiveMenuBarDisplayIdentifier::ID,
                &[],
            )
        },
        Named {
            after: &[1, 0, 7],
            ..plain(
                "ManagedDisplaySetRoleWindow",
                ManagedDisplaySetRoleWindow::ID,
                &[],
            )
        },
        plain(
            "GetMenuBarUsesRTLLayoutOnDisplayLegacy",
            GetMenuBarUsesRTLLayoutOnDisplayLegacy::ID,
            &[],
        ),
        Named {
            after: &[0, 0, 0x10],
            ..plain("CreateApplication", CreateApplication::ID, &[0; 6])
        },
        Named {
            port: PortKind::Session,
            descriptor: Some(Kind::Port),
            after: &[0, 0, 1],
            ..plain("NewConnectionPort", NewConnectionPort::ID, &[])
        },
    ]
};

fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// A body: the NDR record, then `parts`.
fn body(parts: &[&[u8]]) -> Vec<u8> {
    [&[0, 0, 0, 0, 1, 0, 0, 0], &parts.concat()[..]].concat()
}

impl Named {
    /// The request with these descriptors, whose string has this offset word, count and bytes, with `after` after it.
    fn build(
        &self,
        descriptors: &[Kind],
        [offset, count]: [u32; 2],
        bytes: &[u8],
        after: &[u32],
    ) -> Vec<u8> {
        let string = [&words(&[offset, count])[..], bytes].concat();
        descriptors
            .iter()
            .fold(
                MessageBuilder::request(self.id),
                |message, kind| match kind {
                    Kind::Port => message.port(PortHandle(3), Disposition::MoveSend),
                    Kind::Region => message.region(VALUE),
                },
            )
            .body(&body(&[&words(self.before), &string, &words(after)]))
            .build()
    }

    /// The request as the stub wants it but for the string.
    fn request(&self, offset_and_count: [u32; 2], bytes: &[u8]) -> Vec<u8> {
        self.build(
            self.descriptor.as_slice(),
            offset_and_count,
            bytes,
            self.after,
        )
    }

    /// The string a request decodes to, or the routine's own error.
    fn decode(&self, payload: &[u8]) -> Result<String, MigError> {
        match decode(self.port, self.id, payload) {
            Ok(Call::Window(WindowCall::SetProperty(request))) => Ok(request.key),
            Ok(Call::Window(WindowCall::DeleteProperty(request))) => Ok(request.key),
            Ok(Call::Window(WindowCall::SetRegion(request))) => Ok(request.name),
            Ok(Call::Window(WindowCall::DeleteRegion(request))) => Ok(request.name),
            Ok(Call::Connection(ConnectionCall::GetProperty(request))) => Ok(request.name),
            Ok(Call::Connection(ConnectionCall::SetProperty(request))) => Ok(request.key),
            Ok(Call::Connection(ConnectionCall::CursorRegistered(request))) => Ok(request.name),
            Ok(Call::Connection(ConnectionCall::SetCursor(request))) => Ok(request.name),
            Ok(Call::Spaces(SpaceCall::ActiveMenuBarDisplay(request))) => {
                Ok(request.display.to_string())
            }
            Ok(Call::Spaces(SpaceCall::RoleWindow(request))) => Ok(request.display.to_string()),
            Ok(Call::StatusBar(StatusBarCall::UsesRtlLayout(request))) => {
                Ok(request.display.to_string())
            }
            Ok(Call::CreateApplication(request)) => Ok(request.name),
            Ok(Call::NewConnectionPort(request)) => Ok(request.bundle),
            Err(Rejection::Arguments { error, .. }) => Err(error),
            other => panic!("{}: {other:?}", self.routine),
        }
    }
}

/// Check that the request `payload` builds for each of `routines` decodes to `want`, and name every one that does not.
fn assert_each(
    routines: &[Named],
    want: Result<&str, MigError>,
    payload: impl Fn(&Named) -> Vec<u8>,
) {
    let wrong: Vec<_> = routines
        .iter()
        .map(|named| (named.routine, named.decode(&payload(named))))
        .filter(|(_, got)| got.as_deref().map_err(|&error| error) != want)
        .collect();
    assert!(wrong.is_empty(), "want {want:?}, got {wrong:?}");
}

#[test]
fn a_request_with_a_string_is_exactly_as_long_as_its_fields() {
    let string = b"name\0\0\0\0";
    assert_each(&NAMED, Ok("name"), |named| named.request([0, 5], string));
    // A word more than the fields.
    assert_each(&NAMED, Err(MigError::BadArguments), |named| {
        let longer = [named.after, &[0]].concat();
        named.build(named.descriptor.as_slice(), [0, 5], string, &longer)
    });
    // A string's count that is too small. What follows is read from the wrong place, so an out-of-line value's count is wrong
    // too, but the size is what the stubs compare first.
    assert_each(&NAMED, Err(MigError::BadArguments), |named| {
        named.request([0, 2], b"n\0\0\0\0\0\0\0")
    });
}

#[test]
fn a_string_at_the_end_of_a_request_is_padded() {
    let last: Vec<Named> = NAMED
        .into_iter()
        .filter(|named| named.after.is_empty())
        .collect();
    assert_eq!(last.len(), 6);
    assert_each(&last, Err(MigError::BadArguments), |named| {
        // The message ends right after the NUL, which is the first of the last four bytes.
        let mut payload = named.request([0, 5], b"name\0\0\0\0");
        payload.truncate(payload.len() - 3);
        let size = payload.len() as u32;
        payload[4..8].copy_from_slice(&size.to_le_bytes());
        payload
    });
}

/// Only `SetWindowRegionInline` shows its string's limit here: for the other routines the table's size check, which has the
/// same limit in it, refuses a longer string first ([`Rejection::Shape`], the same `MIG_BAD_ARGUMENTS`).
#[test]
fn a_string_has_at_most_0x80_bytes_with_its_nul() {
    let string = |len: usize| {
        let mut bytes = vec![b'n'; len - 1];
        bytes.resize(len.next_multiple_of(4), 0);
        bytes
    };
    let region = [NAMED[3]];
    assert_eq!(region[0].id, SetWindowRegionInline::ID);
    assert_each(&region, Ok(&"n".repeat(0x7f)), |named| {
        named.request([0, 0x80], &string(0x80))
    });
    assert_each(&region, Err(MigError::BadArguments), |named| {
        named.request([0, 0x81], &string(0x81))
    });
    for named in NAMED {
        let limit = if named.id == NewConnectionPort::ID {
            0x400
        } else {
            0x80
        };
        // At the limit every routine takes it.
        let longest = named.request([0, limit], &string(limit as usize));
        assert!(named.decode(&longest).is_ok(), "{}", named.routine);
        if named.id != SetWindowRegionInline::ID {
            let longer = named.request([0, limit + 1], &string(limit as usize + 1));
            assert!(
                matches!(
                    decode(named.port, named.id, &longer),
                    Err(Rejection::Shape { .. })
                ),
                "{}",
                named.routine
            );
        }
    }
}

#[test]
fn a_string_needs_a_nul() {
    assert_each(&NAMED, Err(MigError::BadArguments), |named| {
        named.request([0, 4], b"name")
    });
    // No bytes, so no NUL.
    assert_each(&NAMED, Err(MigError::BadArguments), |named| {
        named.request([0, 0], b"")
    });
    // The padding is searched too.
    assert_each(&NAMED, Ok("nam"), |named| named.request([0, 3], b"nam\0"));
}

#[test]
fn a_string_ends_at_its_first_nul() {
    assert_each(&NAMED, Ok("na"), |named| {
        named.request([0, 6], b"na\0me\0\0\0")
    });
}

#[test]
fn a_strings_offset_word_is_not_read() {
    assert_each(&NAMED, Ok("name"), |named| {
        named.request([0xdead_beef, 5], b"name\0\0\0\0")
    });
}

/// The stub also wants the region padded to four bytes, which nothing can show: a region is whole words, so a count that
/// would need padding is refused with the same error for the region's own sake.
#[test]
fn an_inline_region_has_at_most_0x4000_bytes() {
    /// `SetWindowRegionInline` with a region of `rows` bands one point high, whose encoding is `20 + 16 * rows` bytes.
    fn request(rows: u32) -> Vec<u8> {
        let mut region = vec![0x8000_0000, 2, 0];
        region.extend((1..=rows).flat_map(|bottom| [4, 0, bottom, bottom]));
        region.extend([2, 0x7fff_ffff]);
        let region = words(&region);
        assert!(Region::<WindowLocal>::decode(&region).is_ok());
        MessageBuilder::request(SetWindowRegionInline::ID)
            .body(&body(&[
                &words(&[7, 0, 2]),
                b"n\0\0\0",
                &words(&[region.len() as u32]),
                &region,
            ]))
            .build()
    }
    // 0x3ff4 bytes, and the next longer one, 0x4004.
    let accepted = decode(
        PortKind::Connection,
        SetWindowRegionInline::ID,
        &request(1022),
    );
    assert!(accepted.is_ok());
    assert_eq!(refused(&request(1023)), MigError::BadArguments);
}

#[test]
fn setting_a_property_refuses_descriptors_with_the_stubs_errors() {
    let properties = [NAMED[0], NAMED[1]];
    let build = |named: &Named, descriptors: &[Kind], count: u32| {
        // Long enough that the message without a descriptor is not too short for the table.
        named.build(descriptors, [0, 14], b"a longer name\0\0\0", &[count])
    };
    // A port where the out-of-line value belongs.
    assert_each(&properties, Err(MigError::TypeError), |named| {
        build(named, &[Kind::Port], VALUE_SIZE)
    });
    // A value whose size is not the body's count.
    for count in [0, VALUE_SIZE - 1, VALUE_SIZE + 1, u32::MAX] {
        assert_each(&properties, Err(MigError::TypeError), |named| {
            build(named, &[Kind::Region], count)
        });
    }
    // Two descriptors, whatever the second is.
    for second in [Kind::Port, Kind::Region] {
        assert_each(&properties, Err(MigError::BadArguments), |named| {
            build(named, &[Kind::Region, second], VALUE_SIZE)
        });
    }
    // None, in a message that is marked complex and says so: the count of 0 is where a simple message's body starts.
    assert_each(&properties, Err(MigError::BadArguments), |named| {
        let simple = build(named, &[], VALUE_SIZE);
        let body = [&words(&[0]), Message::parse(&simple).unwrap().body].concat();
        let mut payload = MessageBuilder::request(named.id).body(&body).build();
        payload[3] |= 0x80;
        payload
    });
}

#[test]
fn a_list_may_be_empty_and_fills_its_message() {
    // The windows of `SetWindowListTags`, and the kinds of the two interest lists: the fields before and after the list.
    for (id, before, after) in [
        (SetWindowListTags::ID, &[][..], &[6, 0, 1][..]),
        (SetProcessNotifyInterests::ID, &[2], &[]),
        (SetConnectionNotifyInterests::ID, &[], &[]),
    ] {
        let request = |count: u32, list: &[u32]| {
            let fields = [before, &[count], list, after].concat();
            MessageBuilder::request(id)
                .body(&body(&[&words(&fields)]))
                .build()
        };
        for (count, list) in [(0, vec![]), (2, vec![8, 9]), (0x400, vec![8; 0x400])] {
            let decoded = decode(PortKind::Connection, id, &request(count, &list));
            assert!(decoded.is_ok(), "{id} with {count}: {decoded:?}");
        }
        for (count, list) in [
            (0, vec![8]),
            (1, vec![8, 9]),
            (3, vec![8, 9]),
            (u32::MAX, vec![8]),
        ] {
            assert_eq!(
                refused(&request(count, &list)),
                MigError::BadArguments,
                "{id} with {count}"
            );
        }
    }
    let empty = SetWindowListTags {
        windows: vec![],
        tags: WindowTags::from_low_u64(6),
        clear: true,
    };
    assert_eq!(
        decode(PortKind::Connection, SetWindowListTags::ID, &empty.encode()),
        Ok(Call::Window(WindowCall::SetTags(empty)))
    );
}

/// A request with descriptors: its fields, written as words so that a request can be malformed.
struct Described {
    routine: &'static str,
    id: MessageId,
    port: PortKind,
    /// The bytes of each out-of-line region, or `None` for a port sent with `MOVE_SEND`.
    descriptors: &'static [Option<&'static [u8]>],
    /// How many bytes the count of each region counts as one.
    units: &'static [usize],
    /// The words between the NDR record and the counts of the regions.
    before: &'static [u32],
    /// The words after the counts.
    after: &'static [u32],
}

/// A descriptor to build a request with.
#[derive(Clone, Copy, Debug)]
enum Sent<'a> {
    Port(Disposition),
    Region(&'a [u8]),
}

/// [`EMPTY_REGION`] as bytes.
const EMPTY_REGION_BYTES: &[u8] = &[0, 0, 0, 0x80, 2, 0, 0, 0, 0xff, 0xff, 0xff, 0x7f];

/// An inline string `name` as words: its offset, its count and its padded bytes.
const NAME_WORDS: [u32; 4] = [0, 5, u32::from_le_bytes(*b"name"), 0];

/// Every typed request with descriptors.
static DESCRIBED: [Described; 27] = {
    /// A request on the connection port with one out-of-line region.
    const fn one(
        routine: &'static str,
        id: MessageId,
        region: &'static [Option<&'static [u8]>; 1],
        before: &'static [u32],
        after: &'static [u32],
    ) -> Described {
        Described {
            routine,
            id,
            port: PortKind::Connection,
            descriptors: region,
            units: &[1],
            before,
            after,
        }
    }
    const BYTES: &[Option<&[u8]>; 1] = &[Some(VALUE)];
    const SHAPE: &[Option<&[u8]>; 1] = &[Some(EMPTY_REGION_BYTES)];
    const PROPERTY: &[u32] = &[
        7,
        NAME_WORDS[0],
        NAME_WORDS[1],
        NAME_WORDS[2],
        NAME_WORDS[3],
    ];
    [
        Described {
            port: PortKind::Session,
            ..one(
                "RegisterColorSpace",
                RegisterColorSpace::ID,
                BYTES,
                &[],
                &[],
            )
        },
        one(
            "WindowSetShadowProperties",
            WindowSetShadowProperties::ID,
            BYTES,
            &[7],
            &[],
        ),
        one(
            "SetWindowOpaqueShape",
            SetWindowOpaqueShape::ID,
            SHAPE,
            &[7],
            &[],
        ),
        one(
            "SetWindowEventShape",
            SetWindowEventShape::ID,
            SHAPE,
            &[7],
            &[],
        ),
        one(
            "SetWindowCornerMask",
            SetWindowCornerMask::ID,
            BYTES,
            &[7],
            &[0; 11],
        ),
        one(
            "SetBackgroundEventMaskAndShape",
            SetBackgroundEventMaskAndShape::ID,
            SHAPE,
            &[8],
            &[1],
        ),
        one(
            "SetKeyTranslationTable",
            SetKeyTranslationTable::ID,
            BYTES,
            &[],
            &[],
        ),
        Described {
            descriptors: &[Some(EMPTY_REGION_BYTES), Some(b"")],
            units: &[1, 1],
            ..one("ShapeWindow", ShapeWindow::ID, SHAPE, &[7, 5, 1], &[])
        },
        one("CreateWindow", CreateWindow::ID, SHAPE, &[2], &[0; 4]),
        one("FlushRegion", FlushRegion::ID, SHAPE, &[7], &[]),
        Described {
            descriptors: &[Some(&[7, 0, 0, 0, 8, 0, 0, 0])],
            units: &[4],
            ..one(
                "CopySpacesForWindows",
                CopySpacesForWindows::ID,
                BYTES,
                &[1],
                &[],
            )
        },
        Described {
            descriptors: &[Some(&[1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0])],
            units: &[8],
            ..one(
                "CopyWindowsWithOptionsAndTags",
                CopyWindowsWithOptionsAndTags::ID,
                BYTES,
                &[7],
                &[0x2a2, 0, 0, 0, 0],
            )
        },
        one(
            "SetPressureConfigurationOverride",
            SetPressureConfigurationOverride::ID,
            BYTES,
            &[0, 0],
            &[],
        ),
        one(
            "TrackingRegionSetForceConfig",
            TrackingRegionSetForceConfig::ID,
            BYTES,
            &[9, 0],
            &[],
        ),
        // The list in the message, so nothing out of line.
        Described {
            descriptors: &[Some(b"")],
            ..one(
                "TransactionCommitAsync",
                TransactionCommitAsync::ID,
                BYTES,
                &[4, u32::MAX],
                &[],
            )
        },
        one(
            "AddStructuralRegionOfType",
            AddStructuralRegionOfType::ID,
            SHAPE,
            &[1, 7, 0, 0, 0],
            &[0, 9, 0],
        ),
        one(
            "StructuralRegionSetShape",
            StructuralRegionSetShape::ID,
            SHAPE,
            &[9, 0],
            &[],
        ),
        one(
            "SetWindowProperty",
            SetWindowProperty::ID,
            BYTES,
            PROPERTY,
            &[],
        ),
        one(
            "SetConnectionProperty",
            SetConnectionProperty::ID,
            BYTES,
            PROPERTY,
            &[],
        ),
        // One image of one pixel.
        Described {
            units: &[4],
            ..one(
                "RegisterCursorImages",
                RegisterCursorImages::ID,
                BYTES,
                &[
                    NAME_WORDS[0],
                    NAME_WORDS[1],
                    NAME_WORDS[2],
                    NAME_WORDS[3],
                    1,
                    1,
                    0,
                    0,
                    0,
                    0,
                    1,
                    0,
                    4,
                    1,
                    1,
                    0,
                    1,
                ],
                &[],
            )
        },
        Described {
            descriptors: &[Some(&[0; 116])],
            units: &[116],
            ..one("SetMenuBars", SetMenuBars::ID, BYTES, &[], &[0; 14])
        },
        one("SpaceCreate", SpaceCreate::ID, BYTES, &[1], &[]),
        one(
            "SetPreferencesForWorkspaces",
            SetPreferencesForWorkspaces::ID,
            BYTES,
            &[],
            &[],
        ),
        Described {
            descriptors: &[Some(&[1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0])],
            units: &[8],
            ..one("ShowSpaces", ShowSpaces::ID, BYTES, &[], &[])
        },
        Described {
            descriptors: &[
                Some(&[7, 0, 0, 0, 8, 0, 0, 0]),
                Some(&[1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]),
            ],
            units: &[4, 8],
            ..one(
                "AddWindowsToSpaces",
                AddWindowsToSpaces::ID,
                BYTES,
                &[],
                &[],
            )
        },
        Described {
            descriptors: &[None, None],
            ..one(
                "ReenableUpdateForConnectionSync",
                ReenableUpdateForConnectionSync::ID,
                BYTES,
                &[3],
                &[],
            )
        },
        Described {
            port: PortKind::Session,
            descriptors: &[None],
            ..one(
                "NewConnectionPort",
                NewConnectionPort::ID,
                BYTES,
                &NAME_WORDS,
                &[0, 0, 1],
            )
        },
    ]
};

impl Described {
    /// The descriptors of a request that the stub takes.
    fn sent(&self) -> Vec<Sent<'static>> {
        self.descriptors
            .iter()
            .map(|region| region.map_or(Sent::Port(Disposition::MoveSend), Sent::Region))
            .collect()
    }

    /// The counts of a request that the stub takes: one for each out-of-line region.
    fn counts(&self) -> Vec<u32> {
        self.descriptors
            .iter()
            .flatten()
            .zip(self.units)
            .map(|(region, unit)| (region.len() / unit) as u32)
            .collect()
    }

    /// The request with these descriptors and counts. If the table has one size for the routine, the end of the body is cut
    /// or filled up to that size, because the table's check comes before the routine's own.
    fn build(&self, descriptors: &[Sent<'_>], counts: &[u32]) -> Vec<u8> {
        let mut fields = body(&[&words(self.before), &words(counts), &words(self.after)]);
        let start = 28
            + descriptors
                .iter()
                .map(|sent| match sent {
                    Sent::Port(_) => 12,
                    Sent::Region(_) => 16,
                })
                .sum::<usize>();
        if let RequestSize::Fixed(size) = routine_by_id(self.id).unwrap().size {
            // Two regions alone are already longer than the smallest of these requests.
            fields.resize((size as usize).saturating_sub(start), 0);
        }
        if descriptors.is_empty() {
            // A complex message that says it has no descriptors.
            fields.splice(..0, [0; 4]);
        }
        let mut payload = descriptors
            .iter()
            .fold(
                MessageBuilder::request(self.id),
                |message, sent| match *sent {
                    Sent::Port(disposition) => message.port(PortHandle(3), disposition),
                    Sent::Region(bytes) => message.region(bytes),
                },
            )
            .body(&fields)
            .build();
        payload[3] |= 0x80;
        payload
    }
}

/// Check that each request is refused with `want` (`None`: is taken), and name every one that is not.
fn assert_refusals(
    want: Option<MigError>,
    requests: impl IntoIterator<Item = (&'static Described, String, Vec<u8>)>,
) {
    let mut checked = 0;
    let wrong: Vec<_> = requests
        .into_iter()
        .inspect(|_| checked += 1)
        .map(|(described, what, payload)| {
            // The refusal is the table's check or the routine's own.
            let refusal = decode(described.port, described.id, &payload).err();
            (described.routine, what, refusal.map(|r| r.error()))
        })
        .filter(|(.., got)| *got != want)
        .collect();
    assert!(wrong.is_empty(), "want {want:?}, got {wrong:#?}");
    assert!(checked >= DESCRIBED.len() - 2, "only {checked} requests");
}

#[test]
fn a_request_with_the_descriptors_of_its_routine_is_taken() {
    assert_refusals(
        None,
        DESCRIBED.iter().map(|request| {
            let payload = request.build(&request.sent(), &request.counts());
            (request, String::new(), payload)
        }),
    );
}

#[test]
fn another_number_of_descriptors_a_simple_message_or_a_wrong_size_is_bad_arguments() {
    let bad = Some(MigError::BadArguments);
    assert_refusals(
        bad,
        DESCRIBED.iter().flat_map(|request| {
            let counts = request.counts();
            let mut one_less = request.sent();
            one_less.pop();
            let more = |extra| [request.sent(), vec![extra]].concat();
            [
                vec![],
                one_less,
                more(Sent::Region(VALUE)),
                more(Sent::Port(Disposition::MoveSend)),
            ]
            .map(|sent| {
                let what = format!("{sent:?}");
                (request, what, request.build(&sent, &counts))
            })
        }),
    );
    assert_refusals(
        bad,
        DESCRIBED.iter().map(|request| {
            let mut payload = request.build(&request.sent(), &request.counts());
            payload[3] &= 0x7f;
            (request, "simple".into(), payload)
        }),
    );
    assert_refusals(
        bad,
        DESCRIBED.iter().flat_map(|request| {
            // A word more or less than the fields, between them and the regions.
            let payload = request.build(&request.sent(), &request.counts());
            let size = u32::from_le_bytes(payload[4..8].try_into().unwrap());
            [size - 4, size + 4].map(|wrong| {
                let mut message = payload[..size as usize].to_vec();
                message.resize(wrong as usize, 0);
                message[4..8].copy_from_slice(&wrong.to_le_bytes());
                message.extend(&payload[size as usize..]);
                (request, format!("{wrong} bytes for {size}"), message)
            })
        }),
    );
}

#[test]
fn a_descriptor_of_another_kind_is_a_type_error() {
    assert_refusals(
        Some(MigError::TypeError),
        DESCRIBED.iter().flat_map(|request| {
            let sent = request.sent();
            (0..sent.len()).flat_map(move |index| {
                let sent = request.sent();
                let others = match sent[index] {
                    Sent::Port(_) => vec![Sent::Port(Disposition::CopySend), Sent::Region(VALUE)],
                    Sent::Region(_) => vec![Sent::Port(Disposition::MoveSend)],
                };
                others.into_iter().map(move |other| {
                    let mut wrong = sent.clone();
                    wrong[index] = other;
                    let payload = request.build(&wrong, &request.counts());
                    (request, format!("{other:?} at {index}"), payload)
                })
            })
        }),
    );
}

#[test]
fn a_region_of_another_size_than_its_count_is_a_type_error() {
    assert_refusals(
        Some(MigError::TypeError),
        DESCRIBED.iter().flat_map(|request| {
            let counts = request.counts();
            (0..counts.len()).flat_map(move |index| {
                let counts = request.counts();
                let right = counts[index];
                let by_count = [0, right.wrapping_sub(1), right + 1, u32::MAX]
                    .into_iter()
                    .filter(move |&count| count != right)
                    .map(move |count| {
                        let mut counts = request.counts();
                        counts[index] = count;
                        let payload = request.build(&request.sent(), &counts);
                        (
                            request,
                            format!("count {count} for {right} at {index}"),
                            payload,
                        )
                    });
                // The count stays and the region is one unit longer or shorter.
                let whole = request.descriptors[index].unwrap();
                let unit = request.units[index];
                let longer = [whole, &vec![0; unit]].concat();
                let shorter = whole[..whole.len().saturating_sub(unit)].to_vec();
                let by_size = [longer, shorter]
                    .into_iter()
                    .filter(move |bytes| bytes.len() != whole.len())
                    .map(move |bytes| {
                        let mut sent = request.sent();
                        sent[index] = Sent::Region(&bytes);
                        let payload = request.build(&sent, &counts);
                        (
                            request,
                            format!("{} bytes at {index}", bytes.len()),
                            payload,
                        )
                    });
                by_count.chain(by_size)
            })
        }),
    );
}

#[test]
fn copy_spaces_for_windows_ignores_what_is_left_of_an_odd_size() {
    let request = DESCRIBED
        .iter()
        .find(|request| request.id == CopySpacesForWindows::ID)
        .unwrap();
    let decoded = |bytes: &[u8]| {
        let payload = request.build(&[Sent::Region(bytes)], &[1]);
        match decode(request.port, request.id, &payload) {
            Ok(Call::Connection(ConnectionCall::SpacesForWindows(request))) => Ok(request.windows),
            Err(rejection) => Err(rejection.error()),
            other => panic!("{other:?}"),
        }
    };
    for size in 4..8 {
        let bytes = &[7, 0, 0, 0, 8, 0, 0][..size];
        assert_eq!(decoded(bytes), Ok(vec![WindowId(7)]), "{size} bytes");
    }
    for bytes in [&[7, 0, 0][..], &[7, 0, 0, 0, 8, 0, 0, 0]] {
        assert_eq!(decoded(bytes), Err(MigError::TypeError));
    }
}

#[test]
fn copy_windows_ignores_what_is_left_of_an_odd_size() {
    let request = DESCRIBED
        .iter()
        .find(|request| request.id == CopyWindowsWithOptionsAndTags::ID)
        .unwrap();
    let decoded = |bytes: &[u8], count: u32| {
        let payload = request.build(&[Sent::Region(bytes)], &[count]);
        match decode(request.port, request.id, &payload) {
            Ok(Call::Spaces(SpaceCall::Windows(request))) => Ok(request.spaces),
            Err(rejection) => Err(rejection.error()),
            other => panic!("{other:?}"),
        }
    };
    let two = [1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0];
    for size in 8..16 {
        assert_eq!(
            decoded(&two[..size], 1),
            Ok(vec![SpaceId(1)]),
            "{size} bytes"
        );
    }
    // No Spaces, which asks for all of them.
    assert_eq!(decoded(&[], 0), Ok(vec![]));
    for bytes in [&two[..7], &two] {
        assert_eq!(decoded(bytes, 1), Err(MigError::TypeError));
    }
}

#[test]
fn a_transactions_list_is_in_the_message_or_out_of_line() {
    let request = |inline: &[u8], out_of_line: &[u8]| {
        let mut padded = inline.to_vec();
        padded.resize(inline.len().next_multiple_of(4), 0xaa);
        MessageBuilder::request(TransactionCommitAsync::ID)
            .region(out_of_line)
            .body(&body(&[
                &words(&[inline.len() as u32]),
                &padded,
                &words(&[out_of_line.len() as u32]),
            ]))
            .build()
    };
    let list = [0x16, 0x10, 0x3f, 0xff, 0xff];
    for (inline, out_of_line) in [(&list[..], &[][..]), (&[], &list)] {
        let decoded = decode(
            PortKind::Connection,
            TransactionCommitAsync::ID,
            &request(inline, out_of_line),
        );
        let want = TransactionCommitAsync {
            list: list.to_vec(),
        };
        assert_eq!(decoded, Ok(Call::Window(WindowCall::Commit(want))));
    }
    // In both places, and in neither.
    assert_eq!(refused(&request(&list, &list)), MigError::CgIllegalArgument);
    assert_eq!(refused(&request(&[], &[])), MigError::CgIllegalArgument);
    // The longest list the message takes, and one more byte, which the table's size check refuses first.
    let id = TransactionCommitAsync::ID;
    let longest = decode(
        PortKind::Connection,
        id,
        &request(&vec![0xff; MAX_INLINE_LIST], &[]),
    );
    assert!(longest.is_ok());
    let longer = decode(
        PortKind::Connection,
        id,
        &request(&vec![0xff; MAX_INLINE_LIST + 1], &[]),
    );
    assert_eq!(longer.unwrap_err().error(), MigError::BadArguments);
    // A count that does not fill the message.
    let mut short = request(&list, &[]);
    let at = body_at(&short) + 8;
    short[at..at + 4].copy_from_slice(&4u32.to_le_bytes());
    assert_eq!(refused(&short), MigError::BadArguments);
}

#[test]
fn hot_key_values_are_asked_for_at_most_0x100_at_a_time() {
    let request = |count: u32, hot_keys: usize| {
        let payload = MessageBuilder::request(GetSymbolicHotKeyValuesAndStates::ID)
            .body(&body(&[&words(&[count]), &words(&vec![7; hot_keys])]))
            .build();
        decode(
            PortKind::Session,
            GetSymbolicHotKeyValuesAndStates::ID,
            &payload,
        )
        .map(|_| ())
        .map_err(|rejection| rejection.error())
    };
    for count in [0, 1, 0x100] {
        assert_eq!(request(count, count as usize), Ok(()));
    }
    for (count, hot_keys) in [(0, 1), (2, 1), (1, 2), (u32::MAX, 1), (0x101, 0x101)] {
        assert_eq!(request(count, hot_keys), Err(MigError::BadArguments));
    }
}
