use euclid::{Rect, point2, size2};
use sugarplum_models::{AppearanceTheme, DockOrientation, DockReason, ReturnCode};
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::*;

/// A reply with the fields the relay owns (bits, reply port) set as in , and the bytes the stub left
/// uninitialized (0xaa in the recording) taken from .
pub(crate) fn same_as(ours: &[u8], recorded: &[u8], uninitialized: &[usize]) -> (Vec<u8>, Vec<u8>) {
    let mut ours = ours.to_vec();
    ours[..4].copy_from_slice(&recorded[..4]);
    ours[8..20].copy_from_slice(&recorded[8..20]);
    let mut recorded = recorded.to_vec();
    for &at in uninitialized {
        recorded[at] = ours[at];
    }
    (ours, recorded)
}

#[test]
fn every_field_of_a_reply_has_its_own_place() {
    fn body(reply: &impl ReplyMessage) -> Vec<u8> {
        Message::parse(&reply.encode()).unwrap().body[8..].to_vec()
    }
    assert_eq!(
        body(&SetNotificationsReply {
            status: ReturnCode::SUCCESS,
            word: ProcessNotificationMask::from_bits_retain(0x0403_0201)
        }),
        [0, 0, 0, 0, 1, 2, 3, 4]
    );
    assert_eq!(
        body(&GetAppearanceThemeReply {
            theme: AppearanceTheme(0x0403_0201)
        }),
        [0, 0, 0, 0, 1, 2, 3, 4]
    );
    assert_eq!(
        body(&GetDebugOptionsReply {
            options: Word(0x0403_0201)
        }),
        [0, 0, 0, 0, 1, 2, 3, 4]
    );
    assert_eq!(
        body(&GetSpaceManagementModeReply {
            mode: 0x0807_0605_0403_0201
        }),
        [0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]
    );
    assert_eq!(
        body(&GetWindowServerTimebaseReply {
            numerator: 0x0403_0201,
            denominator: 0x0807_0605
        }),
        [0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]
    );
}

/// The 24 bytes of the Dock's rectangle, which it both broadcasts and sets: (43, 730, 1193, 70), reason 5, at the bottom.
const DOCK_RECT: [u32; 6] = [0x422c_0000, 0x4436_8000, 0x4495_2000, 0x428c_0000, 5, 2];

#[test]
fn the_dock_sets_and_broadcasts_its_rectangle_as_recorded() {
    let recorded = |words: &[u32]| {
        words
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect::<Vec<_>>()
    };
    let rect = recorded(&DOCK_RECT);
    let set = SetDockRectWithReason {
        rect: Rect::new(point2(43.0, 730.0), size2(1193.0, 70.0)),
        reason: DockReason(5),
        orientation: DockOrientation::Bottom,
    };
    let bytes = [&recorded(&[0, 56, 0, 0, 0, 29446, 0, 1])[..], &rect].concat();
    assert_eq!(set.encode(), bytes);
    assert_eq!(
        SetDockRectWithReason::decode(&Message::parse(&bytes).unwrap()),
        Ok(set)
    );
    let post = PostBroadcastNotification {
        kind: NotifyKind::DOCK_RECT,
        payload: rect.clone(),
    };
    let bytes = [
        &recorded(&[0, 64, 0, 0, 0, 29322, 0, 1, 1201, 24])[..],
        &rect,
    ]
    .concat();
    assert_eq!(post.encode(), bytes);
    assert_eq!(
        PostBroadcastNotification::decode(&Message::parse(&bytes).unwrap()),
        Ok(post)
    );
}
