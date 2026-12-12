//! Built-in arrow cursor for the software cursor of the DRM backend.

/// Cursor width in logical pixels.
pub const WIDTH: usize = 12;
/// Cursor height in logical pixels.
pub const HEIGHT: usize = 19;

/// `X` is the black outline, `.` the white fill and a space is transparent.
/// The hotspot is the tip at (0, 0).
const ROWS: [&str; HEIGHT] = [
    "X           ",
    "XX          ",
    "X.X         ",
    "X..X        ",
    "X...X       ",
    "X....X      ",
    "X.....X     ",
    "X......X    ",
    "X.......X   ",
    "X........X  ",
    "X.....XXXXX ",
    "X..X..X     ",
    "X.X X..X    ",
    "XX  X..X    ",
    "X    X..X   ",
    "     X..X   ",
    "      X..X  ",
    "      X..X  ",
    "       XX   ",
];

/// The arrow as premultiplied ARGB8888 bytes (little-endian: B, G, R, A).
pub fn argb8888() -> Vec<u8> {
    let mut out = Vec::with_capacity(WIDTH * HEIGHT * 4);
    for row in ROWS {
        for pixel in row.bytes() {
            out.extend_from_slice(match pixel {
                b'X' => &[0, 0, 0, 255],
                b'.' => &[255, 255, 255, 255],
                _ => &[0, 0, 0, 0],
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_have_the_declared_width() {
        assert!(ROWS.iter().all(|row| row.len() == WIDTH));
    }

    #[test]
    fn bitmap_dimensions_and_tip() {
        let bitmap = argb8888();
        assert_eq!(bitmap.len(), WIDTH * HEIGHT * 4);
        assert_eq!(&bitmap[..4], &[0, 0, 0, 255]);
        // The pixel right of the tip is transparent.
        assert_eq!(&bitmap[4 * 2..4 * 3], &[0, 0, 0, 0]);
    }
}
