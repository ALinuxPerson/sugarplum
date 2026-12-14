//! Result codes and option bits that cross the socket or Apple's ABI.

use num_enum::{IntoPrimitive, TryFromPrimitive};

/// A `CGError`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoPrimitive, TryFromPrimitive)]
#[repr(i32)]
pub enum CgError {
    /// `kCGErrorSuccess`.
    Success = 0,
    /// `kCGErrorFailure`.
    Failure = 1000,
    /// `kCGErrorIllegalArgument`.
    IllegalArgument = 1001,
}

impl CgError {
    /// The value returned through the C ABI.
    #[inline]
    pub const fn code(self) -> i32 {
        self as i32
    }
}

/// Why a screenshot failed. Success is zero on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoPrimitive, TryFromPrimitive)]
#[repr(i32)]
pub enum ScreenshotError {
    /// The file name is invalid.
    Name = 1,
    /// The requested mode is not available on this backend.
    Unsupported = 2,
    /// The session is not active.
    Inactive = 3,
    /// Rendering or readback failed.
    Render = 4,
    /// Encoding or writing the file failed.
    Write = 5,
}

bitflags::bitflags! {
    /// What a screenshot includes.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct ScreenshotFlags: u32 {
        /// Draw the pointer.
        const CURSOR = 1;
        /// Capture the output buffer, including letterbox.
        const OUTPUT = 2;
    }
}
