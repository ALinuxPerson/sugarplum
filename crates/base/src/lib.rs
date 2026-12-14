//! Wire protocol between SkyLight and WindowServer.

pub mod input;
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
/// Create at the requested bounds, with the backing type in `arg0`.
pub const OP_CREATE: u32 = 1;
/// Change window bounds. A nonzero `arg0` preserves the server's origin.
pub const OP_SHAPE: u32 = 2;
pub const OP_MOVE: u32 = 3;
/// Stack relative to the global window ID in `w` (zero for no reference).
/// Placement 2 raises above all windows in its stacking group.
pub const OP_ORDER: u32 = 4;
/// Set the title. A nonzero `arg0` identifies an AppKit status-item popup.
pub const OP_TITLE: u32 = 5;
/// Publish a frame for the current window size in `w` and `h`, with the
/// stride in `arg0` and the producer's frame counter in `seq`.
pub const OP_FLUSH: u32 = 6;
pub const OP_RELEASE: u32 = 7;
pub const OP_LEVEL: u32 = 8;
pub const OP_ACTIVATE_PID: u32 = 9;
/// Activation policy, client to WindowServer, sent once on connect before the first `OP_CREATE`.
/// `arg0` is 0 for a regular app, or 1 for a UI element or background-only app (`LSUIElement` or
/// `LSBackgroundOnly` true), which launching never activates.
pub const OP_APP_POLICY: u32 = 10;
/// `OP_APP_POLICY` `arg0` for a regular app.
pub const APP_POLICY_REGULAR: i32 = 0;
/// `OP_APP_POLICY` `arg0` for a UI element or background-only app.
pub const APP_POLICY_UI_ELEMENT: i32 = 1;
/// Register (arg0 = 1) or remove (0) a sorted menu-bar window.
pub const OP_STATUS_ITEM: u32 = 11;
/// Register an app socket. The reply carries its connection ID in `w`
/// and the session's display configuration in `text`.
pub const OP_CONNECT: u32 = 12;
/// Query the accepted geometry of a global window ID in `wid`.
pub const OP_WINDOW_BOUNDS: u32 = 13;
/// Find the visible window at logical desktop pixel (`x`, `y`).
/// The reply gives its ID, origin and owner (connection ID in `w`).
/// An empty hit has `wid` and `w` equal to zero.
pub const OP_WINDOW_AT: u32 = 14;
/// Query window metadata by global ID. The reply carries the level in `x`,
/// backing type in `y`, flags in `w`, and owner connection in `h`. The first
/// 16 bytes of `text` hold tags, followed by the little-endian f64 resolution.
pub const OP_WINDOW_METADATA: u32 = 15;
pub const WINDOW_ORDERED: u32 = 1;
pub const WINDOW_OPAQUE: u32 = 2;
/// Set the window's opacity flag (`arg0`).
pub const OP_WINDOW_OPACITY: u32 = 16;
/// Set the window resolution (little-endian f64 in the first 8 bytes of `text`).
pub const OP_WINDOW_RESOLUTION: u32 = 17;
/// Apply the first 16 bytes of `text` as a tag mask. Nonzero `arg0` clears bits.
pub const OP_WINDOW_TAGS: u32 = 18;
/// Spaces request. The header's `w` holds the byte length of its JSON payload.
pub const OP_SPACES: u32 = 19;
/// Query the session pointer. Reply: logical position in x/y and input snapshot in text.
pub const OP_POINTER_STATE: u32 = 20;
/// Query the visible Dock in top-left desktop coordinates (x/y/w/h).
/// In the reply `text`, two little-endian i32s hold orientation and reason.
pub const OP_DOCK_BOUNDS: u32 = 21;
/// Spaces reply. Echoes `seq`; `arg0` is the Spaces status and `w` is the payload length.
pub const OP_SPACES_REPLY: u32 = 109;
/// Reply to a request. Echoes `seq`, with zero in `arg0` on success.
/// CREATE replies carry the window ID and accepted bounds.
pub const OP_REPLY: u32 = 107;
/// Successful MOVE or SHAPE reply with the server's accepted bounds.
/// SkyLight applies these bounds on its reader before handling subsequent events.
pub const OP_REPLY_FRAME: u32 = 108;
/// WindowServer to owner, top-left desktop coordinates for a registered item.
pub const OP_STATUS_FRAME: u32 = 106;
/// Keyboard and pointer events carry the session's modifier state after the event in `h`.
pub const INPUT_CAPS_LOCK: u32 = 1;
pub const INPUT_LEFT_SHIFT: u32 = 1 << 1;
pub const INPUT_RIGHT_SHIFT: u32 = 1 << 2;
pub const INPUT_LEFT_CONTROL: u32 = 1 << 3;
pub const INPUT_RIGHT_CONTROL: u32 = 1 << 4;
pub const INPUT_LEFT_OPTION: u32 = 1 << 5;
pub const INPUT_RIGHT_OPTION: u32 = 1 << 6;
pub const INPUT_LEFT_COMMAND: u32 = 1 << 7;
pub const INPUT_RIGHT_COMMAND: u32 = 1 << 8;
pub const OP_POINTER_MOTION: u32 = 100;
pub const OP_POINTER_BUTTON: u32 = 101;
pub const OP_KEYBOARD_KEY: u32 = 102;
pub const OP_APP_ACTIVATE: u32 = 103;
pub const OP_KEYBOARD_LAYOUT: u32 = 104;
/// Screenshot request and reply, between a tool and WindowServer.
///
/// Request: `seq` is chosen by the client, `text` is the output file name (1 to 23 bytes of
/// `[A-Za-z0-9._-]`, no leading `.`, ending in `.png`) and `arg0` holds flags: bit 0 includes the
/// cursor and bit 1 captures the output buffer, including letterbox, instead of the desktop.
/// Reply, sent to the requesting pid: the same `seq`, `arg0` = 0 on success or a positive error
/// code, and `w`/`h` set to the image size on success.
pub const OP_SCREENSHOT: u32 = 105;
/// `OP_SCREENSHOT` request flag: draw the cursor.
pub const SCREENSHOT_CURSOR: i32 = 1;
/// `OP_SCREENSHOT` request flag: capture the output buffer instead of the desktop.
pub const SCREENSHOT_OUTPUT: i32 = 2;

pub const MAIN_DISPLAY_ID: u32 = 1;

/// The fixed logical desktop mode for a WindowServer session. Output scaling
/// and letterboxing are compositor details and do not change this mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayConfig {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
}

impl DisplayConfig {
    pub fn write(self, reply: &mut AquaIpcMsg) {
        reply.text[..4].copy_from_slice(&self.width.to_le_bytes());
        reply.text[4..8].copy_from_slice(&self.height.to_le_bytes());
        reply.text[8..12].copy_from_slice(&self.refresh_hz.to_le_bytes());
    }

    pub fn read(reply: &AquaIpcMsg) -> Self {
        let read =
            |offset: usize| u32::from_le_bytes(reply.text[offset..offset + 4].try_into().unwrap());
        Self {
            width: read(0),
            height: read(4),
            refresh_hz: read(8),
        }
    }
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
        assert_eq!(frame.op, OP_RELEASE);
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
    fn screenshot_op_is_distinct() {
        let ops = [
            OP_CREATE,
            OP_SHAPE,
            OP_MOVE,
            OP_ORDER,
            OP_TITLE,
            OP_FLUSH,
            OP_RELEASE,
            OP_LEVEL,
            OP_ACTIVATE_PID,
            OP_APP_POLICY,
            OP_POINTER_MOTION,
            OP_POINTER_BUTTON,
            OP_KEYBOARD_KEY,
            OP_APP_ACTIVATE,
            OP_KEYBOARD_LAYOUT,
            OP_SCREENSHOT,
            OP_STATUS_ITEM,
            OP_STATUS_FRAME,
            OP_CONNECT,
            OP_WINDOW_BOUNDS,
            OP_WINDOW_AT,
            OP_WINDOW_METADATA,
            OP_WINDOW_OPACITY,
            OP_WINDOW_RESOLUTION,
            OP_WINDOW_TAGS,
            OP_SPACES,
            OP_POINTER_STATE,
            OP_DOCK_BOUNDS,
            OP_REPLY,
            OP_REPLY_FRAME,
            OP_SPACES_REPLY,
        ];
        let mut sorted = ops.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ops.len());
        assert_eq!(SCREENSHOT_CURSOR & SCREENSHOT_OUTPUT, 0);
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
