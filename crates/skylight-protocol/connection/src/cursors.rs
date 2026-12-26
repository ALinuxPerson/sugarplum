//! Cursors: the names they are registered by, their images, and showing and hiding them.

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::body::{BodyReader, Words};
use sugarplum_skylight_protocol_base::message::{MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::wire;

pub use replies::*;
pub use requests::*;

/// How many times the session's cursor was changed. A client compares the number it got for its cursor with the one in the
/// scoreboard (`shmem::Page::EventScoreboard`), at 0x10, to see whether that cursor is still the current one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CursorSeed(pub u32);

wire!(newtype Field: CursorSeed);

/// One drawing of a cursor, among the pixels of a [`RegisterCursorImages`]. A cursor has one for each scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorImage {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels, of all frames together.
    pub height: u32,
    /// Its first pixel.
    pub first: u32,
    /// How many pixels it has: the width times the height in every sample. The server does not read it.
    pub count: u32,
}

impl CursorImage {
    /// Whether the image lies inside `pixels` pixels.
    const fn fits(self, pixels: usize) -> bool {
        let end = (self.width as u64 * self.height as u64).checked_add(self.first as u64);
        matches!(end, Some(end) if end <= pixels as u64)
    }
}

impl Words for CursorImage {
    const WORDS: usize = 4;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        let [width, height, first, count] = body.value()?;
        Ok(Self {
            width,
            height,
            first,
            count,
        })
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value([self.width, self.height, self.first, self.count])
    }
}

#[cfg(test)]
mod tests;
