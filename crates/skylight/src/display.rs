//! Virtual display exposed to the Big Sur windowing frameworks.

use a4d_base::BYTES_PER_PIXEL;

pub struct VirtualDisplay {
    pub id: u32,
    pub width: u32,
    pub height: u32,
}

pub const DISPLAY: VirtualDisplay = VirtualDisplay {
    id: 1,
    width: 1280,
    height: 800,
};

impl VirtualDisplay {
    pub fn mode_description(&self, requested_length: usize) -> [u8; 0xd4] {
        let mut bytes = [0; 0xd4];
        let row_bytes = self.width * BYTES_PER_PIXEL;
        let refresh_rate = 60;
        let fields = [
            (0x04, 7),
            (0x08, self.width),
            (0x0c, self.height),
            (0x10, BYTES_PER_PIXEL),
            (0x14, row_bytes),
            (0x18, BYTES_PER_PIXEL * 8),
            (0x1c, 8),
            (0x20, 3),
            (0x24, refresh_rate),
            (0x28, self.width),
            (0x2c, self.height),
            (0xb4, 1),
            (0xb8, 0xd4),
            (0xbc, refresh_rate << 16),
            (0xc8, self.width),
            (0xcc, self.height),
            (0xd0, 1.0f32.to_bits()),
        ];
        for (offset, value) in fields {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes[0x30..0x51].copy_from_slice(b"--------RRRRRRRRGGGGGGGGBBBBBBBB\0");

        // AppKit also requests the older layout with its timing fields at 0x74.
        if requested_length == 0x84 {
            bytes[0x74..0x78].copy_from_slice(&1u32.to_le_bytes());
            bytes[0x78..0x7c].copy_from_slice(&0x84u32.to_le_bytes());
            bytes[0x7c..0x80].copy_from_slice(&(refresh_rate << 16).to_le_bytes());
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::DISPLAY;

    #[test]
    fn mode_description_layouts() {
        let current = DISPLAY.mode_description(0xd4);
        assert_eq!(current[0x08..0x10], [0, 5, 0, 0, 0x20, 3, 0, 0]);
        assert_eq!(
            current[0xb4..0xc0],
            [1, 0, 0, 0, 0xd4, 0, 0, 0, 0, 0, 60, 0]
        );
        assert_eq!(current[0x74..0x84], [0; 16]);
        let legacy = DISPLAY.mode_description(0x84);
        assert_eq!(
            legacy[0x74..0x84],
            [1, 0, 0, 0, 0x84, 0, 0, 0, 0, 0, 60, 0, 0, 0, 0, 0]
        );
    }
}
