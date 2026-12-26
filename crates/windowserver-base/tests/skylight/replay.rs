//! Our replies compared with the recorded ones, byte for byte, but for the bytes that are listed here.

use std::ops::Range;

use sugarplum_models::MessageId;
use sugarplum_skylight_protocol::message::Message;

/// What the recording has in the bytes of a reply that need not be the recorded ones.
#[derive(Clone, Copy, PartialEq)]
enum Recorded {
    /// 0xaa, which is checked: Big Sur doesn't set them, so they are what was on its stack.
    Unset,
    /// A value that ours need not have, for the reason in the table.
    Other,
}

/// The bytes of a routine's reply that need not be the recorded ones, with the reasons. Offsets are from the NDR record, so
/// the status is at 8.
const fn exceptions(id: MessageId) -> &'static [(Range<usize>, Recorded)] {
    match id.0 {
        // WindowIsOrderedIn and others: the three bytes after a boolean, which is one byte.
        29262 | 29329 | 29374 | 29470 | 29471 | 29472 | 29588 | 29641 | 29672 => {
            &[(13..16, Recorded::Unset)]
        }
        // AddSurface: the surface's id, which each server chooses.
        29290 => &[(12..16, Recorded::Other)],
        // GetPortStreamOutofline: how many bytes of events there are. What caused them is not in the fixture.
        29317 => &[(8..12, Recorded::Other)],
        // GetKeyFocusProcess: the front app and whether there is one, which the fixture does not say. Then as for the booleans.
        29339 => &[(12..21, Recorded::Other), (21..24, Recorded::Unset)],
        // CreateWindow: the ids of the window and of the connection, which each server chooses.
        29463 => &[(8..16, Recorded::Other)],
        // SpaceCreate: the Space's id, which each server chooses.
        29528 => &[(12..20, Recorded::Other)],
        // CopyManagedDisplaySpaces: the length of a property list. Ours has the same content in 3 bytes less, because it has
        // an equal number only once.
        29556 => &[(8..12, Recorded::Other)],
        // ReserveStructuralRegionIDRange: the first id, which each server chooses.
        29645 => &[(12..20, Recorded::Other)],
        _ => &[],
    }
}

/// Bytes that this server answers differently from Big Sur, though it should not: it doesn't know the rule.
pub(crate) struct KnownDifference {
    pub(crate) id: MessageId,
    /// Where they are, from the NDR record.
    pub(crate) at: usize,
    pub(crate) ours: &'static [u8],
    pub(crate) recorded: &'static [u8],
    /// What differs.
    pub(crate) what: &'static str,
}

/// The comparison of a whole recording.
pub(crate) struct Replies {
    known: &'static [KnownDifference],
    /// Whether each known difference was there.
    seen: Vec<bool>,
}

impl Replies {
    pub(crate) fn new(known: &'static [KnownDifference]) -> Self {
        Self {
            known,
            seen: vec![false; known.len()],
        }
    }

    /// Compare the answer to the request `step` with the recorded reply. Not compared are the ports, the memory out of line,
    /// which is not in the fixture, and what [`exceptions`] and the known differences list.
    #[track_caller]
    pub(crate) fn compare(&mut self, step: usize, id: MessageId, ours: &[u8], recorded: &[u8]) {
        let [ours, recorded] = [ours, recorded].map(|reply| Message::parse(reply).unwrap());
        let shape = |reply: &Message<'_>| {
            let kinds = reply.descriptors.iter().map(std::mem::discriminant);
            let header = reply.header;
            (header.id, header.size, kinds.collect::<Vec<_>>())
        };
        let request = format!("request {step}, routine {id}");
        assert_eq!(shape(&ours), shape(&recorded), "{request}");
        let (mut ours, theirs) = (ours.body.to_vec(), recorded.body);
        assert_eq!(ours.len(), theirs.len(), "{request}");

        // The reply of a one-way routine is never sent, and its stub doesn't set the NDR record.
        if theirs.starts_with(&[0xaa; 8]) {
            ours[..8].fill(0xaa);
        }
        for (bytes, recorded) in exceptions(id) {
            if *recorded == Recorded::Unset {
                let unset = theirs[bytes.clone()].iter().all(|&byte| byte == 0xaa);
                assert!(unset, "{request}: bytes {bytes:?} are set");
            }
            ours[bytes.clone()].copy_from_slice(&theirs[bytes.clone()]);
        }
        for (difference, seen) in self.known.iter().zip(&mut self.seen) {
            let bytes = difference.at..difference.at + difference.ours.len();
            if difference.id == id
                && ours[bytes.clone()] == *difference.ours
                && theirs[bytes.clone()] == *difference.recorded
            {
                ours[bytes].copy_from_slice(difference.recorded);
                *seen = true;
            }
        }
        assert_eq!(ours, theirs, "{request}");
    }

    /// Check that every known difference was there: one that is gone is to be taken off the list.
    #[track_caller]
    pub(crate) fn finish(self) {
        for (difference, seen) in self.known.iter().zip(self.seen) {
            let (id, what) = (difference.id, difference.what);
            assert!(seen, "routine {id} is as recorded now: {what}");
        }
    }
}
