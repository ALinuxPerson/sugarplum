//! The types of fields that requests of several modules carry.

use std::fmt;

use sugarplum_models::DisplayUuid;

use crate::body::{BodyReader, Codec, LossyText};
use crate::message::{MessageBuilder, MigError};

/// A display as a client names it in text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisplayIdentifier {
    /// Its UUID, written as Apple writes one.
    Uuid(DisplayUuid),
    /// Any other text, as sent.
    Other(String),
}

impl DisplayIdentifier {
    /// The display that Apple's server finds by it. `Main` and a UUID of zeros are the main display, and `None` is a text that
    /// names none.
    #[must_use]
    pub fn uuid(&self) -> Option<DisplayUuid> {
        let uuid = match self {
            Self::Uuid(uuid) => *uuid,
            Self::Other(text) if text == "Main" => DisplayUuid::MAIN,
            Self::Other(text) => text.parse().ok()?,
        };
        Some(if uuid.into_bytes() == [0; 16] {
            DisplayUuid::MAIN
        } else {
            uuid
        })
    }
}

impl From<String> for DisplayIdentifier {
    /// A UUID in another form, such as in lower case, is [`Other`](Self::Other), so that every text is written back as it was.
    fn from(text: String) -> Self {
        match text.parse::<DisplayUuid>() {
            Ok(uuid) if uuid.to_string() == text => Self::Uuid(uuid),
            _ => Self::Other(text),
        }
    }
}

impl fmt::Display for DisplayIdentifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Uuid(uuid) => uuid.fmt(f),
            Self::Other(text) => f.write_str(text),
        }
    }
}

impl<const MAX: usize> Codec<DisplayIdentifier> for LossyText<MAX> {
    fn read(body: &mut BodyReader<'_>) -> Result<DisplayIdentifier, MigError> {
        <Self as Codec<String>>::read(body).map(DisplayIdentifier::from)
    }
    fn write(value: &DisplayIdentifier, message: MessageBuilder) -> MessageBuilder {
        message.string(&value.to_string())
    }
}
