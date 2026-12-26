//! The tags and the named properties of a window.

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::body::{BodyReader, Codec, OutOfLine};
use sugarplum_skylight_protocol_base::formats::plist::{Plist, Value};
use sugarplum_skylight_protocol_base::message::{MessageBuilder, MigError};

pub use replies::*;
pub use requests::*;

/// A value of a window property: what the recordings carry (a binary plist with one object).
#[derive(Clone, Debug, PartialEq)]
pub enum PropertyValue {
    /// A boolean.
    Bool(bool),
    /// A number.
    Real(f64),
    /// A string.
    String(String),
    /// Anything else, as sent.
    Other(Plist),
}

impl PropertyValue {
    /// The value of a property list. A root object that is a boolean, an integer, a real or a string is decoded (an integer
    /// becomes a number); any other object, and a list that does not [read](Plist::read), is [`PropertyValue::Other`].
    #[must_use]
    pub fn from_plist(plist: Plist) -> Self {
        match plist.read() {
            Some(Value::Boolean(flag)) => Self::Bool(flag),
            // `FadeDuration` arrives as an integer when it is whole; it is a number all the same.
            Some(Value::Integer(number)) => match (number.as_signed(), number.as_unsigned()) {
                (Some(number), _) => Self::Real(number as f64),
                (None, Some(number)) => Self::Real(number as f64),
                (None, None) => Self::Other(plist),
            },
            Some(Value::Real(number)) => Self::Real(number),
            Some(Value::String(text)) => Self::String(text),
            _ => Self::Other(plist),
        }
    }

    /// The value as a property list (`Other` as the one it holds).
    #[must_use]
    pub fn to_plist(&self) -> Plist {
        match self {
            Self::Other(plist) => plist.clone(),
            Self::Bool(flag) => Plist::write(&Value::Boolean(*flag)),
            Self::String(text) => Plist::write(&Value::String(text.clone())),
            Self::Real(real) => Plist::write(&Value::Real(*real)),
        }
    }
}

impl Codec<PropertyValue> for OutOfLine {
    const REGIONS: usize = 1;
    fn read(body: &mut BodyReader<'_>) -> Result<PropertyValue, MigError> {
        <Self as Codec<Plist>>::read(body).map(PropertyValue::from_plist)
    }
    fn write(value: &PropertyValue, message: MessageBuilder) -> MessageBuilder {
        <Self as Codec<Plist>>::write(&value.to_plist(), message)
    }
}

#[cfg(test)]
mod tests;
