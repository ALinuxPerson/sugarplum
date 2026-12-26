//! The fields that messages of several groups carry: their types, and the values that mean something of their own.

use std::fmt;

use sugarplum_models::DisplayUuid;

use crate::body::{BodyReader, Codec, LossyText};
use crate::message::{MessageBuilder, MigError};

/// The preferred position of a status item that has none.
pub const NO_PREFERRED_POSITION: f32 = f32::MAX;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_displays_identifier_is_its_uuid_or_any_other_text() {
        let main = "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF";
        for (text, want) in [
            (main, DisplayIdentifier::Uuid(DisplayUuid::MAIN)),
            ("Main", DisplayIdentifier::Other("Main".into())),
            (
                &main.to_lowercase(),
                DisplayIdentifier::Other(main.to_lowercase()),
            ),
        ] {
            let identifier = DisplayIdentifier::from(text.to_string());
            assert_eq!(identifier, want);
            assert_eq!(identifier.to_string(), text);
        }
    }

    #[test]
    fn a_displays_identifier_names_the_display_apples_server_finds() {
        let uuid = |text: &str| DisplayIdentifier::from(text.to_string()).uuid();
        let other: DisplayUuid = "A4DA117B-2067-4430-8001-000000000001".parse().unwrap();
        assert_eq!(uuid(&other.to_string()), Some(other));
        assert_eq!(uuid(&other.to_string().to_lowercase()), Some(other));
        for main in ["Main", "00000000-0000-0000-0000-000000000000"] {
            assert_eq!(uuid(main), Some(DisplayUuid::MAIN));
        }
        for none in ["", "main", "Displays"] {
            assert_eq!(uuid(none), None);
        }
    }
}
