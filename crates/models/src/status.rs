//! Result codes and option bits that cross the socket or Apple's ABI.

use num_enum::{IntoPrimitive, TryFromPrimitive};
use serde::{Deserialize, Serialize};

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

/// Why a screenshot or a window list could not be saved. The harness's scripts read the numbers.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, IntoPrimitive, Serialize, Deserialize, derive_more::Display,
)]
#[repr(i32)]
pub enum ScreenshotError {
    /// The file name is invalid.
    #[display("invalid name")]
    Name = 1,
    /// The requested mode is not available on this backend.
    #[display("unsupported mode")]
    Unsupported = 2,
    /// The session is not active.
    #[display("session inactive")]
    Inactive = 3,
    /// Rendering or readback failed.
    #[display("render failed")]
    Render = 4,
    /// Encoding or writing the file failed.
    #[display("write failed")]
    Write = 5,
}

bitflags::bitflags! {
    /// What a screenshot includes.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ScreenshotFlags: u32 {
        /// Draw the pointer.
        const CURSOR = 1;
        /// Capture the output buffer, including letterbox.
        const OUTPUT = 2;
    }
}
