use sugarplum_models::{DesktopRect, TransformPlacement, WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::{Reply, ReplyMessage, RequestMessage};

use super::*;
use crate::tests::recorded_request;

#[test]
fn a_window_transform_is_set_as_recorded() {
    // The first and the third step of the animation that opens window 0x3f in `goal27-mig-paired-3`, and the first of the
    // slide of window 0x49.
    let animation = TransformPlacement(0x800_0000);
    for (placement, wid, bits) in [
        (
            animation,
            0x3f,
            [0x447a_0000, 0x447a_0000, 0xc88e_ec60, 0xc868_3080],
        ),
        (
            animation,
            0x3f,
            [0x4070_414c, 0x4070_414c, 0xc449_babc, 0xc423_dcb5],
        ),
        (
            TransformPlacement(0x800_0001),
            0x49,
            [0x3f80_0000, 0x3f80_0000, 0, 0x41fc_a95c],
        ),
    ] {
        let [a, d, tx, ty] = bits;
        let recorded = recorded_request(
            SetWindowTransform::ID,
            &[
                0,
                1,
                placement.0.cast_unsigned(),
                0,
                wid,
                a,
                0,
                0,
                d,
                tx,
                ty,
            ],
        );
        assert_eq!(recorded.len(), 68);
        let [a, d, tx, ty] = bits.map(f32::from_bits);
        let request = SetWindowTransform {
            placement,
            options: 0,
            wid: WindowId(wid),
            transform: euclid::Transform2D::new(a, 0.0, 0.0, d, tx, ty),
        };
        let message = Message::parse(&recorded).unwrap();
        assert_eq!(SetWindowTransform::decode(&message), Ok(request));
        assert_eq!(request.encode(), recorded);
    }
}

#[test]
fn an_opening_window_grows_about_its_centre() {
    // The first recorded transform, for a window of 586 by 476: the inverse of the picture at a thousandth of the size.
    let transform = euclid::Transform2D::<f32, WindowLocal, WindowLocal>::new(
        1000.0, 0.0, 0.0, 1000.0, -292_707.0, -237_762.0,
    );
    let centre = euclid::point2(293.0, 238.0);
    assert_eq!(transform.transform_point(centre), centre);
    let corner = transform
        .inverse()
        .unwrap()
        .transform_point(euclid::point2(0.0, 0.0));
    assert!((corner.x - 292.707).abs() < 1e-3 && (corner.y - 237.762).abs() < 1e-3);
}

#[test]
fn snapping_rectangles_are_asked_for_and_answered_as_recorded() {
    // `goal27-mig-paired-3`: TextEdit's window at 118 54 with Calculator's at 840 60, when its resize starts.
    let recorded = recorded_request(GetWindowSnappingRects2::ID, &[0, 1, 0x3f, 32, 0, 4, 0]);
    let request = GetWindowSnappingRects2 {
        wid: WindowId(0x3f),
        max_rects: 32,
        max_screens: 4,
    };
    let message = Message::parse(&recorded).unwrap();
    assert_eq!(GetWindowSnappingRects2::decode(&message), Ok(request));
    assert_eq!(request.encode(), recorded);

    let snap = |rect| SnappingRect {
        rect,
        edges: SnappingEdges::all(),
    };
    let calculator = snap(DesktopRect::new(840, 60, 232, 321));
    let dock = snap(DesktopRect::new(43, 730, 1193, 70));
    let reply = GetWindowSnappingRects2Reply::new(
        &request,
        vec![calculator, dock],
        vec![DesktopRect::new(0, 0, 1280, 800)],
        Some(DesktopRect::new(118, 54, 601, 491)),
    );
    let bytes = reply.encode();
    assert_eq!(bytes.len(), 208);
    #[rustfmt::skip]
    let words = [
        0_u32, 2, // The status and the number of rectangles.
        0, 0x408a_4000, 0, 0x404e_0000, 0, 0x406d_0000, 0, 0x4074_1000, // Calculator.
        0, 0x4045_8000, 0, 0x4086_d000, 0, 0x4092_a400, 0, 0x4051_8000, // The Dock.
        2, 0xf, 0, 0xf, 0, // Their edges.
        2, 0, // All of them.
        1, 0, 0, 0, 0, 0, 0x4094_0000, 0, 0x4089_0000, // The display.
        1, 0, // All of them.
        0, 0x405d_8000, 0, 0x404b_0000, 0, 0x4082_c800, 0, 0x407e_b000, // The window.
    ];
    let want = words.map(u32::to_le_bytes).concat();
    assert_eq!(Message::parse(&bytes).unwrap().body[8..], want);
}

#[test]
fn a_snapping_reply_counts_what_it_has_no_room_for() {
    let rects = vec![
        SnappingRect {
            rect: DesktopRect::new(0, 0, 10, 10),
            edges: SnappingEdges::all(),
        };
        MAX_SNAPPING_RECTS + 1
    ];
    let screens = vec![DesktopRect::new(0, 0, 1280, 800)];
    let reply = |max_rects, max_screens| {
        let request = GetWindowSnappingRects2 {
            wid: WindowId(1),
            max_rects,
            max_screens,
        };
        GetWindowSnappingRects2Reply::new(&request, rects.clone(), screens.clone(), None)
    };
    for (max, count) in [(0, 0), (3, 3), (u64::MAX, MAX_SNAPPING_RECTS)] {
        let reply = reply(max, max);
        assert_eq!(
            (reply.rects.len(), reply.total_rects),
            (count, 1025),
            "{max}"
        );
        assert_eq!(
            (reply.screens.len(), reply.total_screens),
            (count.min(1), 1)
        );
    }
    // A window that does not exist: no frame, which is not the frame of an empty window.
    let bytes = reply(0, 0).encode();
    assert_eq!(bytes[bytes.len() - 32..], [0xff; 32]);
}

#[test]
fn movement_groups_are_changed_and_answered_as_recorded() {
    // `goal27-mig-paired-3`: TextEdit's window 0x3f gets its first child window, which it loses later.
    let (wid, member) = (WindowId(0x3f), WindowId(0x47));
    let add = AddWindowToWindowMovementGroup { wid, member };
    let recorded = recorded_request(AddWindowToWindowMovementGroup::ID, &[0, 1, 0x3f, 0x47]);
    let message = Message::parse(&recorded).unwrap();
    assert_eq!(AddWindowToWindowMovementGroup::decode(&message), Ok(add));
    assert_eq!(add.encode(), recorded);

    let remove = RemoveWindowFromWindowMovementGroup { wid, member };
    let recorded = recorded_request(RemoveWindowFromWindowMovementGroup::ID, &[0, 1, 0x3f, 0x47]);
    let message = Message::parse(&recorded).unwrap();
    assert_eq!(
        RemoveWindowFromWindowMovementGroup::decode(&message),
        Ok(remove)
    );
    assert_eq!(remove.encode(), recorded);
    // The recorded replies are a status of 0, with garbage for the NDR record.
    let status = Reply::<AddWindowToWindowMovementGroup>::payload(&()).unwrap();
    assert_eq!((status.len(), &status[32..]), (36, &[0; 4][..]));

    // No recording has it: the request of the stub, 36 bytes.
    let clear = ClearWindowMovementGroup { wid }.encode();
    let expected = recorded_request(ClearWindowMovementGroup::ID, &[0, 1, 0x3f]);
    assert_eq!((clear.len(), clear), (36, expected));

    // The reply after 0x4b was attached to 0x49: one window out of line and a count of 4 bytes.
    let group = MovementGroupReply {
        windows: vec![WindowId(0x4b)],
    }
    .encode();
    let message = Message::parse(&group).unwrap();
    assert_eq!(message.header.size, 56);
    assert_eq!(message.region(0), Some(&[0x4b, 0, 0, 0][..]));
    assert_eq!(message.body[8..], [4, 0, 0, 0]);
}
