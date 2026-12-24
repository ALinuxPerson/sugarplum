//! The rectangles of an app's background event shape, carried after a
//! [`ClientMessage::BackgroundEvents`](crate::ClientMessage::BackgroundEvents)
//! frame: 16 bytes each, little-endian `x`, `y` (`i32`), `width`, `height` (`u32`).

mod raw;

use sugarplum_models::DesktopRect;
use zerocopy::IntoBytes;

use raw::RawRect;

/// The most rectangles a shape keeps. Later ones are dropped.
pub const MAX_RECTS: usize = 64;

const RECT_LEN: usize = size_of::<RawRect>();

/// The payload for `rects`, at most [`MAX_RECTS`] of them.
pub fn encode(rects: &[DesktopRect]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(rects.len().min(MAX_RECTS) * RECT_LEN);
    for rect in rects.iter().take(MAX_RECTS) {
        bytes.extend_from_slice(RawRect::from(rect).as_bytes());
    }
    bytes
}

/// The rectangles in a payload. A trailing partial rectangle and anything past
/// [`MAX_RECTS`] is ignored.
pub fn decode(payload: &[u8]) -> Vec<DesktopRect> {
    payload
        .as_chunks::<RECT_LEN>()
        .0
        .iter()
        .take(MAX_RECTS)
        .map(|chunk| {
            let rect: RawRect = zerocopy::transmute!(*chunk);
            rect.into()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_round_trip_and_are_capped() {
        let rects = [DesktopRect::new(-3, 4, 5, 6), DesktopRect::new(0, 0, 1, 1)];
        assert_eq!(decode(&encode(&rects)), rects);
        let many = vec![DesktopRect::new(0, 0, 1, 1); MAX_RECTS + 5];
        assert_eq!(decode(&encode(&many)).len(), MAX_RECTS);
        assert_eq!(decode(&[1, 2, 3]), []);
    }

    #[test]
    fn rectangles_keep_their_bytes_and_a_partial_one_is_ignored() {
        let rects = [DesktopRect::new(-3, 4, 5, 6)];
        let mut bytes = encode(&rects);
        assert_eq!(
            bytes,
            [0xfd, 0xff, 0xff, 0xff, 4, 0, 0, 0, 5, 0, 0, 0, 6, 0, 0, 0]
        );
        bytes.extend_from_slice(&[1; 15]);
        assert_eq!(decode(&bytes), rects);
    }
}
