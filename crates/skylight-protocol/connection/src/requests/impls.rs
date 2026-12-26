//! The connection-level requests that are decoded by hand, and the check of a hot key's modifiers.

use sugarplum_models::{EventFlags, MessageId};
use sugarplum_skylight_protocol_base::body::{BodyReader, MAX_NAME, Words};
use sugarplum_skylight_protocol_base::message::{Disposition, Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::base::MAX_CURSOR_IMAGE_WORDS;
use super::{ReenableUpdateForConnectionSync, RegisterCursorImages, SetHotKey};
use crate::replies::RegisterCursorImagesReply;
use crate::{CursorImage, KeyEquivalent};

/// The bytes of a cursor's pixel.
const PIXEL_BYTES: usize = 4;

impl RequestMessage for ReenableUpdateForConnectionSync {
    const ID: MessageId = MessageId(29238);
    type Reply = ();

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let ([coalescing_port, semaphore], mut body) = BodyReader::with_ports(message)?;
        let seed = body.value()?;
        body.finish()?;
        Ok(Self {
            coalescing_port,
            semaphore,
            seed,
        })
    }

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::request(Self::ID)
            .port(self.coalescing_port, Disposition::MoveSend)
            .port(self.semaphore, Disposition::MoveSend)
            .ndr()
            .value(self.seed)
            .build()
    }
}

impl RequestMessage for RegisterCursorImages {
    const ID: MessageId = MessageId(29493);
    type Reply = RegisterCursorImagesReply;

    /// The stub ignores the words after the last whole image.
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let mut body = BodyReader::with_regions(message, 1)?;
        let name = body.string(MAX_NAME)?.to_utf8()?;
        let for_session = body.value()?;
        let make_current = body.value()?;
        let size: [f32; 2] = body.value()?;
        let hot_spot: [f32; 2] = body.value()?;
        let frames = body.value()?;
        let frame_duration = body.value()?;
        let words: Vec<u32> = body.list(MAX_CURSOR_IMAGE_WORDS)?;
        let pixels = body.region(PIXEL_BYTES)?.to_vec();
        body.finish()?;
        let (images, _) = words.as_chunks();
        let images: Vec<_> = images
            .iter()
            .map(|&[width, height, first, count]| CursorImage {
                width,
                height,
                first,
                count,
            })
            .collect();
        let held = pixels.len() / PIXEL_BYTES;
        if !images.iter().all(|image| image.fits(held)) {
            return Err(MigError::CgIllegalArgument);
        }
        Ok(Self {
            name,
            for_session,
            make_current,
            size: size.into(),
            hot_spot: hot_spot.into(),
            frames,
            frame_duration,
            images,
            pixels,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let words = (self.images.len() * CursorImage::WORDS) as u32;
        let message = MessageBuilder::request(Self::ID)
            .ndr()
            .string(&self.name)
            .value(self.for_session)
            .value(self.make_current)
            .value(self.size.to_array())
            .value(self.hot_spot.to_array())
            .value(self.frames)
            .value(self.frame_duration)
            .value(words);
        self.images
            .iter()
            .fold(message, |message, &image| message.value(image))
            .counted_region(&self.pixels, PIXEL_BYTES)
            .build()
    }
}

impl SetHotKey {
    /// Whether the modifiers are ones a hot key can have: any at all, or some of Shift, Control, Option, Command, the numeric
    /// pad and Fn (`and ecx, 0xbe0000` in `__XSetHotKey`).
    #[must_use]
    pub const fn has_valid_modifiers(&self) -> bool {
        const ALLOWED: EventFlags = EventFlags::SHIFT
            .union(EventFlags::CONTROL)
            .union(EventFlags::ALTERNATE)
            .union(EventFlags::COMMAND)
            .union(EventFlags::NUMERIC_PAD)
            .union(EventFlags::SECONDARY_FN);
        let modifiers = self.key.modifiers;
        modifiers.bits() == KeyEquivalent::ANY_MODIFIERS.bits() || ALLOWED.contains(modifiers)
    }
}
