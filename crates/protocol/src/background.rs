//! The rectangles of an app's background event shape, carried after a
//! [`ClientMessage::BackgroundEvents`](crate::ClientMessage::BackgroundEvents)
//! frame: 16 bytes each, little-endian `x`, `y` (`i32`), `width`, `height` (`u32`).

use sugarplum_models::DesktopRect;

/// The most rectangles a shape keeps. Later ones are dropped.
pub const MAX_RECTS: usize = 64;

const RECT_LEN: usize = 16;

/// The payload for `rects`, at most [`MAX_RECTS`] of them.
pub fn encode(rects: &[DesktopRect]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(rects.len().min(MAX_RECTS) * RECT_LEN);
    for rect in rects.iter().take(MAX_RECTS) {
        bytes.extend_from_slice(&rect.origin.x.to_le_bytes());
        bytes.extend_from_slice(&rect.origin.y.to_le_bytes());
        bytes.extend_from_slice(&rect.size.width.to_le_bytes());
        bytes.extend_from_slice(&rect.size.height.to_le_bytes());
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
            let word = |at: usize| [chunk[at], chunk[at + 1], chunk[at + 2], chunk[at + 3]];
            DesktopRect::new(
                i32::from_le_bytes(word(0)),
                i32::from_le_bytes(word(4)),
                u32::from_le_bytes(word(8)),
                u32::from_le_bytes(word(12)),
            )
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
}
