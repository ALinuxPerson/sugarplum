use euclid::{Rect, point2, size2};
use sugarplum_models::{
    ContextId, DisplayId, OrderMode, OrderPlace, PixelScale, SurfaceId, WindowId,
};
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::{Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::*;

/// The window and the surface of the recorded requests, which are Dock's first after it starts again.
const WID: WindowId = WindowId(0x44);
const SURFACE: SurfaceId = SurfaceId(0x1009);

/// Check that a request is these words after its header, as recorded in `goal27-mig-dock`, both ways.
#[track_caller]
fn assert_recorded<R: RequestMessage + PartialEq + std::fmt::Debug>(request: &R, words: &[u32]) {
    let recorded = MessageBuilder::request(R::ID)
        .ndr()
        .body(
            &words
                .iter()
                .flat_map(|word| word.to_le_bytes())
                .collect::<Vec<_>>(),
        )
        .build();
    assert_eq!(request.encode(), recorded);
    assert_eq!(
        R::decode(&Message::parse(&recorded).unwrap()).as_ref(),
        Ok(request)
    );
}

#[test]
fn docks_first_surface_is_made_as_recorded() {
    assert_recorded(&AddSurface { wid: WID }, &[0x44]);
    let shape = ShapeSurfaceInline {
        wid: WID,
        surface: SURFACE,
        bounds: Rect::new(point2(0, 0), size2(1280, 800)),
        shape: None,
    };
    assert_recorded(&shape, &[0x44, 0x1009, 0, 0, 0x500, 0x320, 0]);
    let opacity = SetSurfaceOpacity {
        wid: WID,
        surface: SURFACE,
        opaque: false,
    };
    assert_recorded(&opacity, &[0x44, 0x1009, 0]);
    let bind = BindSurface {
        wid: WID,
        surface: SURFACE,
        content: SurfaceContent::LayerContext(ContextId(0x75ec_ef90)),
        flags: 0,
    };
    assert_recorded(&bind, &[0x44, 0x1009, 4, 0, 0x75ec_ef90]);
    let order = OrderSurface {
        wid: WID,
        surface: SURFACE,
        place: OrderMode::Place(OrderPlace::Above),
        relative: SurfaceId::NONE,
    };
    assert_recorded(&order, &[0x44, 0x1009, 1, 0]);
}

#[test]
fn a_surfaces_content_keeps_its_kind_and_id() {
    // Only kind 4 is in a recording. The number 3 and the id of no content have no meaning, and are kept.
    let other = |kind, id| SurfaceContent::Other { kind, id };
    for (content, kind, id) in [
        (SurfaceContent::Window(WindowId(9)), 1, 9),
        (SurfaceContent::Display(DisplayId(9)), 2, 9),
        (SurfaceContent::LayerContext(ContextId(9)), 4, 9),
        (other(SurfaceContent::NOTHING, 7), 0, 7),
        (other(SurfaceContent::REFUSED, 7), 3, 7),
        (other(u32::MAX, 7), u32::MAX, 7),
    ] {
        let bind = BindSurface {
            wid: WID,
            surface: SURFACE,
            content,
            flags: 0x10,
        };
        assert_recorded(&bind, &[0x44, 0x1009, kind, 0x10, id]);
    }
}

#[test]
fn a_surface_can_be_ordered_below_another_scaled_and_removed() {
    // No recording has these: the layouts are the stubs'.
    let below = OrderSurface {
        wid: WID,
        surface: SURFACE,
        place: OrderMode::Place(OrderPlace::Below),
        relative: SurfaceId(0x100a),
    };
    assert_recorded(&below, &[0x44, 0x1009, u32::MAX, 0x100a]);
    let scale = SetSurfaceResolution {
        wid: WID,
        surface: SURFACE,
        resolution: PixelScale::new(2.0),
    };
    assert_eq!(scale.encode().len(), 44);
    assert_recorded(&scale, &[0x44, 0x1009, 0x4000_0000]);
    let remove = RemoveSurface {
        wid: WID,
        surface: SURFACE,
    };
    assert_recorded(&remove, &[0x44, 0x1009]);
    assert_recorded(&RemoveAllSurfaces { wid: WID }, &[0x44]);
}

#[test]
fn a_surfaces_shape_is_an_inline_region() {
    let shaped = ShapeSurfaceInline {
        wid: WID,
        surface: SURFACE,
        bounds: Rect::new(point2(-4, 8), size2(20, 10)),
        shape: Some(Region::from_box(euclid::Box2D::from_origin_and_size(
            point2(0, 0),
            size2(20, 10),
        ))),
    };
    let bytes = shaped.encode();
    assert_eq!(
        ShapeSurfaceInline::decode(&Message::parse(&bytes).unwrap()),
        Ok(shaped)
    );
    // Bytes that are not a region are status 1000, and a count that is not the message's is a bad argument.
    let mut garbage = bytes.clone();
    garbage[60..64].copy_from_slice(&1_u32.to_le_bytes());
    let mut short = bytes;
    short[56..60].copy_from_slice(&4_u32.to_le_bytes());
    for (bytes, want) in [
        (garbage, MigError::CgFailure),
        (short, MigError::BadArguments),
    ] {
        assert_eq!(
            ShapeSurfaceInline::decode(&Message::parse(&bytes).unwrap()),
            Err(want)
        );
    }
}

#[test]
fn a_new_surface_is_a_status_and_its_number() {
    let reply = AddSurfaceReply { surface: SURFACE }.encode();
    assert_eq!(reply.len(), 40);
    assert_eq!(
        reply[24..],
        [0, 1, 0, 0x1009_u32].map(u32::to_le_bytes).concat()
    );
}
