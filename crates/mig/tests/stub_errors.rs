//! What a stub takes and which errors it answers for a request that passes the table's size check but is wrong inside, read
//! from the disassembly of `__XCreateWindow`, `__XShapeWindow` and the stubs named below in Big Sur's SkyLight (`20G1443`):
//!
//! - `CreateWindow`: a descriptor that is not one out-of-line region, or a region whose size is not the body's count,
//!   is `MIG_TYPE_ERROR`; a backing type outside 2, 3 and 5 is status 1001; a null or zero-size region, or one that
//!   `CGSCreateRegionFromData` refuses, is status 1000. The 12-byte empty region is a region: Calculator sends it in 16 of 22
//!   `CreateWindow` samples and gets a window.
//! - `ShapeWindow`: a descriptor that is not out-of-line, or a size that is not its count, is `MIG_TYPE_ERROR`.
//! - `NewConnectionPort`: a descriptor that is not a port is `MIG_TYPE_ERROR`.
//! - The requests with an inline string, `SetWindowProperty`, `DeleteWindowProperty`, `SetWindowRegionInline`,
//!   `DeleteWindowRegion`, `GetConnectionProperty`, `SetConnectionProperty`, `IsCursorRegistered`, `SetRegisteredCursor`,
//!   `CreateApplication` and `NewConnectionPort`: the message is exactly as long as its fields with the string padded to four,
//!   the string has a NUL and is at most `0x80` bytes with it (`NewConnectionPort`: `0x400`), else `MIG_BAD_ARGUMENTS`. It
//!   ends at the first NUL, and the offset word before its count is not read.
//! - `SetWindowRegionInline`: the inline region is at most `0x4000` bytes, else `MIG_BAD_ARGUMENTS`.
//! - `SetWindowProperty` and `SetConnectionProperty`: not exactly one descriptor is `MIG_BAD_ARGUMENTS`; a descriptor that is
//!   not out-of-line, or a size that is not the body's count, is `MIG_TYPE_ERROR`.
//! - `SetWindowListTags`, `SetProcessNotifyInterests` and `SetConnectionNotifyInterests`: the count is at most `0x400` and
//!   the message is exactly as long as it says, else `MIG_BAD_ARGUMENTS`. No windows, or no kinds, is a valid request.

use euclid::{point2, size2};
use sugarplum_mig::connection::{
    ConnectionCall, GetConnectionProperty, IsCursorRegistered, SetConnectionProperty,
    SetRegisteredCursor,
};
use sugarplum_mig::handshake::NewConnectionPort;
use sugarplum_mig::message::{Disposition, Message, MessageBuilder, MigError};
use sugarplum_mig::region::{Region, Unestablished};
use sugarplum_mig::request::{Call, Rejection, decode};
use sugarplum_mig::routine::RequestMessage;
use sugarplum_mig::session::{
    CreateApplication, SetConnectionNotifyInterests, SetProcessNotifyInterests,
};
use sugarplum_mig::window::{
    CreateWindow, DeleteWindowProperty, DeleteWindowRegion, SetWindowListTags, SetWindowProperty,
    SetWindowRegionInline, ShapeWindow, WindowCall,
};
use sugarplum_models::{
    BackingType, MessageId, PortHandle, PortKind, WindowId, WindowLocal, WindowTags,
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
const NAMED: [Named; 10] = {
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
}

#[test]
fn a_string_at_the_end_of_a_request_is_padded() {
    let last: Vec<Named> = NAMED
        .into_iter()
        .filter(|named| named.after.is_empty())
        .collect();
    assert_eq!(last.len(), 5);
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
