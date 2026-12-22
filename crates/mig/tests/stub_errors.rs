//! The errors a stub answers for a request that is the right size but wrong inside, read from `__XCreateWindow`,
//! `__XShapeWindow` and `__XNewConnectionPort` in Big Sur's SkyLight (`20G1443`):
//!
//! - `CreateWindow`: a descriptor that is not one out-of-line region, or a region whose size is not the body's count,
//!   is `MIG_TYPE_ERROR`; a backing type outside 2, 3 and 5 is status 1001; a null or zero-size region, or one that
//!   `CGSCreateRegionFromData` refuses, is status 1000. The 12-byte empty region is a region: Calculator sends it in 16 of 22
//!   `CreateWindow` samples and gets a window.
//! - `ShapeWindow`: a descriptor that is not out-of-line, or a size that is not its count, is `MIG_TYPE_ERROR`.
//! - `NewConnectionPort`: a descriptor that is not a port is `MIG_TYPE_ERROR`.

use euclid::{point2, size2};
use sugarplum_mig::message::{Message, MessageBuilder, MigError};
use sugarplum_mig::region::{Region, Unestablished};
use sugarplum_mig::request::{Rejection, decode};
use sugarplum_mig::routine::RequestMessage;
use sugarplum_mig::window::{CreateWindow, ShapeWindow};
use sugarplum_models::{BackingType, PortKind, WindowId, WindowTags};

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
        .port(
            sugarplum_models::PortHandle(3),
            sugarplum_mig::message::Disposition::MoveSend,
        )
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
    let not_a_port = MessageBuilder::request(sugarplum_mig::handshake::NewConnectionPort::ID)
        .region(b"abcd")
        .body(&[0; 8 + 4 + 4 + 12])
        .build();
    assert_eq!(
        refused_on(PortKind::Session, &not_a_port),
        MigError::TypeError
    );
}
