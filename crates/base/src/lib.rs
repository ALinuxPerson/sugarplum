//! Wire protocol between SkyLight and WindowServer.

pub mod input;
pub mod protocol;
pub mod spaces;

use std::path::PathBuf;

/// Big Sur kCGStatusWindowLevel.
pub const STATUS_LEVEL: i32 = 25;
pub const FRAME_LEN: usize = 64;
pub const SOCKET_PATH: &str = "/tmp/aqua-windowserver.sock";
pub const DARLING_HOST_ROOT: &str = "/Volumes/SystemRoot";
pub const BYTES_PER_PIXEL: u32 = 4;
pub const BITMAP_INFO_ARGB8888: u32 = 0x2002;

pub fn backing_path(pid: u32, wid: u32) -> PathBuf {
    PathBuf::from(format!("/tmp/aqua-win-{pid}-{wid}.shm"))
}

pub const AQUA_MAGIC: u32 = 0x4151_5541;
/// Keyboard and pointer events carry the session's modifier state after the event.
pub const INPUT_CAPS_LOCK: u32 = 1;
pub const INPUT_LEFT_SHIFT: u32 = 1 << 1;
pub const INPUT_RIGHT_SHIFT: u32 = 1 << 2;
pub const INPUT_LEFT_CONTROL: u32 = 1 << 3;
pub const INPUT_RIGHT_CONTROL: u32 = 1 << 4;
pub const INPUT_LEFT_OPTION: u32 = 1 << 5;
pub const INPUT_RIGHT_OPTION: u32 = 1 << 6;
pub const INPUT_LEFT_COMMAND: u32 = 1 << 7;
pub const INPUT_RIGHT_COMMAND: u32 = 1 << 8;

pub const MAIN_DISPLAY_ID: u32 = 1;

/// The fixed logical desktop mode for a WindowServer session. Output scaling
/// and letterboxing are compositor details and do not change this mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayConfig {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AquaIpcMsg {
    pub magic: u32,
    pub op: u32,
    pub wid: u32,
    pub pid: u32,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub arg0: i32,
    pub seq: u32,
    pub text: [u8; 24],
}

const _: () = assert!(std::mem::size_of::<AquaIpcMsg>() == FRAME_LEN);

impl AquaIpcMsg {
    pub fn new(op: u32) -> Self {
        Self {
            magic: AQUA_MAGIC,
            op,
            wid: 0,
            pid: 0,
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            arg0: 0,
            seq: 0,
            text: [0; 24],
        }
    }

    pub fn from_bytes(buf: &[u8; FRAME_LEN]) -> Self {
        let mut text = [0u8; 24];
        text.copy_from_slice(&buf[40..64]);
        Self {
            magic: u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]),
            op: u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]),
            wid: u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]),
            pid: u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]),
            x: i32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]),
            y: i32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]),
            w: u32::from_le_bytes([buf[24], buf[25], buf[26], buf[27]]),
            h: u32::from_le_bytes([buf[28], buf[29], buf[30], buf[31]]),
            arg0: i32::from_le_bytes([buf[32], buf[33], buf[34], buf[35]]),
            seq: u32::from_le_bytes([buf[36], buf[37], buf[38], buf[39]]),
            text,
        }
    }

    pub fn to_bytes(&self) -> [u8; FRAME_LEN] {
        let mut out = [0u8; FRAME_LEN];
        out[0..4].copy_from_slice(&self.magic.to_le_bytes());
        out[4..8].copy_from_slice(&self.op.to_le_bytes());
        out[8..12].copy_from_slice(&self.wid.to_le_bytes());
        out[12..16].copy_from_slice(&self.pid.to_le_bytes());
        out[16..20].copy_from_slice(&self.x.to_le_bytes());
        out[20..24].copy_from_slice(&self.y.to_le_bytes());
        out[24..28].copy_from_slice(&self.w.to_le_bytes());
        out[28..32].copy_from_slice(&self.h.to_le_bytes());
        out[32..36].copy_from_slice(&self.arg0.to_le_bytes());
        out[36..40].copy_from_slice(&self.seq.to_le_bytes());
        out[40..64].copy_from_slice(&self.text);
        out
    }

    /// Store up to 23 bytes, leaving a terminating NUL.
    fn set_text(&mut self, text: &str) {
        let bytes = text.as_bytes();
        let length = bytes.len().min(self.text.len() - 1);
        self.text[..length].copy_from_slice(&bytes[..length]);
    }

    pub fn text_str(&self) -> String {
        let end = self
            .text
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.text.len());
        String::from_utf8_lossy(&self.text[..end]).into_owned()
    }
}

/// Return the host path as seen from inside a Darling prefix.
pub fn darling_host_path(path: &std::path::Path) -> PathBuf {
    let mut rooted = PathBuf::from(DARLING_HOST_ROOT);
    rooted.push(path.strip_prefix("/").unwrap_or(path));
    rooted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_frame() {
        let bytes = *b"AUQA\x07\0\0\0\x64\0\0\0\x02\x01\0\0\xfe\xff\xff\xff\x01\0\0\0\x10\0\0\0\x20\0\0\0\xff\xff\xff\xff\x03\0\0\0abcdefghijklmnopqrstuvwx";
        let frame = AquaIpcMsg::from_bytes(&bytes);
        assert_eq!(frame.magic, AQUA_MAGIC);
        assert_eq!(
            protocol::ClientMessage::decode(&frame),
            Some(protocol::ClientMessage::Release { wid: 100 })
        );
        assert_eq!(frame.wid, 100);
        assert_eq!(frame.pid, 258);
        assert_eq!(
            (frame.x, frame.y, frame.w, frame.h, frame.arg0, frame.seq),
            (-2, 1, 16, 32, -1, 3)
        );
        assert_eq!(frame.text_str(), "abcdefghijklmnopqrstuvwx");
        assert_eq!(frame.to_bytes(), bytes);
    }

    #[test]
    fn darling_paths() {
        assert_eq!(
            darling_host_path(std::path::Path::new(SOCKET_PATH)),
            PathBuf::from("/Volumes/SystemRoot/tmp/aqua-windowserver.sock")
        );
        assert_eq!(
            darling_host_path(&backing_path(258, 100)),
            PathBuf::from("/Volumes/SystemRoot/tmp/aqua-win-258-100.shm")
        );
    }
}
