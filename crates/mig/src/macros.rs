//! The macros that declare what the server decodes: `request!` for one routine's request, `calls!` for the enum of a
//! module's requests, and `wire!` for the types of fields that only wrap a number or a set of flags.
//!
//! # `request!`
//!
//! The type of a request and its [`RequestMessage`](crate::routine::RequestMessage).
//!
//! ```text
//! request! {
//!     /// `GetKeyFocusProcess` (29339): ...
//!     GetKeyFocusProcess = 29339
//! }
//! request! {
//!     /// `SetWindowProperty` (29248): ...
//!     SetWindowProperty = 29248 {
//!         /// The window.
//!         wid: WindowId,
//!         /// The key.
//!         key: String as Name,
//!         /// The value.
//!         value: PropertyValue as OutOfLine,
//!     }
//! }
//! ```
//!
//! - The name and the number are the type's and the request's message id.
//! - Without braces the request is a bare header, and the type a unit struct.
//! - The fields are in the order of the wire, which is what the message is read and written by. Out-of-line regions are in the
//!   order of their descriptors, and each is a field where its count is in the body.
//! - `as` names the [`Codec`](crate::body::Codec) that reads and writes a field. Without it the field is
//!   [`Plain`](crate::body::Plain): a type that is a fixed number of words.
//! - The documentation and attributes go to the type or field they are on. A type with fields is `Clone`, `Debug` and
//!   `PartialEq`, and takes the traits that only some requests can have from a `#[derive(Copy, Eq)]` of its own. A bare
//!   request is `Copy` and `Eq` too.
//!
//! The decoder follows the rules in [`crate::body`]: the descriptors are checked first, then the fields are read, and the
//! message must end where they do. A request that needs more than its codecs, such as another error for a region it cannot
//! read, implements `RequestMessage` by hand.
//!
//! # `calls!`
//!
//! An enum with a variant for each request, declared by `request!` or by hand.
//!
//! ```text
//! calls! {
//!     /// A decoded request of a window's backing.
//!     BackingCall {
//!         Info(GetWindowBackingInfo),
//!         Flush(FlushRegion),
//!     }
//! }
//! ```
//!
//! It has the ids it decodes as `IDS`, a `decode` that is `None` for any other id, and an `encode`. A variant's documentation
//! is a link to its request.
//!
//! [`Call`](crate::request::Call), which has every request, takes two more blocks: `groups` are variants that hold another
//! such enum, tried in order for an id that none of its own requests has, and `otherwise` is the variant for a request that
//! is not decoded. `decode` never returns that one, and `encode` is `None` for it.
//!
//! # `wire!`
//!
//! The [`Field`](crate::body::Field) or [`Words`](crate::body::Words) of types that are carried as the number they hold.
//!
//! ```text
//! wire!(newtype Field: Pid, WindowId);
//! wire!(bitflags Field: EventFlags, EventMask);
//! wire!(newtype u64: SpaceId);
//! ```
//!
//! - `newtype Field` is for a tuple struct around another `Field`, such as a `u32`, and is that field's word.
//! - `bitflags Field` is for a `bitflags` set of a `u32`. It keeps the bits that have no name.
//! - `newtype u64` is for a tuple struct around a `u64`, which is two words: the low, then the high.
//!
//! A type that is converted on the way, or has a layout of its own, implements the trait by hand.

/// Declare a request, as the [module](self) describes.
macro_rules! request {
    // The codec of a field, which is `Plain` if none is named.
    (@codec) => { $crate::body::Plain };
    (@codec $codec:ty) => { $codec };

    ($(#[$meta:meta])* $name:ident = $id:literal) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name;

        impl $crate::routine::RequestMessage for $name {
            const ID: $crate::MessageId = $crate::MessageId($id);

            fn decode(_: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                Ok(Self)
            }

            fn encode(&self) -> Vec<u8> {
                $crate::message::MessageBuilder::request(Self::ID).build()
            }
        }
    };

    ($(#[$meta:meta])* $name:ident = $id:literal {
        $($(#[$field_meta:meta])* $field:ident: $ty:ty $(as $codec:ty)?),+ $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name {
            $($(#[$field_meta])* pub $field: $ty,)+
        }

        impl $crate::routine::RequestMessage for $name {
            const ID: $crate::MessageId = $crate::MessageId($id);

            fn decode(message: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                let regions = [$(
                    <$crate::macros::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::REGIONS
                ),+];
                let mut body = $crate::body::BodyReader::with_regions(message, regions.iter().sum())?;
                let request = Self {$(
                    $field: <$crate::macros::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::read(&mut body)?,
                )+};
                body.finish()?;
                Ok(request)
            }

            fn encode(&self) -> Vec<u8> {
                let message = $crate::message::MessageBuilder::request(Self::ID).ndr();
                $(let message = <$crate::macros::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::write(
                    &self.$field,
                    message,
                );)+
                message.build()
            }
        }
    };
}

/// Declare the enum of a list of requests, as the [module](self) describes.
macro_rules! calls {
    ($(#[$meta:meta])* $name:ident {
        $($variant:ident($request:ident)),+ $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub enum $name {
            $(
                #[doc = concat!("[`", stringify!($request), "`].")]
                $variant($request),
            )+
        }

        impl $name {
            /// The ids of the requests it decodes.
            pub const IDS: &[$crate::MessageId] =
                &[$(<$request as $crate::routine::RequestMessage>::ID),+];

            /// Decode a request that passed the generic check, or `None` if `id` is not one of these.
            ///
            /// # Errors
            ///
            /// Returns the error the stub would reply when the arguments are wrong.
            pub fn decode(
                id: $crate::MessageId,
                message: &$crate::message::Message<'_>,
            ) -> Option<Result<Self, $crate::message::MigError>> {
                match id {
                    $(<$request as $crate::routine::RequestMessage>::ID => Some(
                        <$request as $crate::routine::RequestMessage>::decode(message).map(Self::$variant),
                    ),)+
                    _ => None,
                }
            }

            /// The request as the relay forwards it.
            #[must_use]
            pub fn encode(&self) -> Vec<u8> {
                match self {
                    $(Self::$variant(request) => $crate::routine::RequestMessage::encode(request),)+
                }
            }
        }
    };

    ($(#[$meta:meta])* $name:ident {
        $($variant:ident($request:ident)),+ $(,)?
    }
    groups {
        $($(#[$group_meta:meta])* $group:ident($calls:ident)),+ $(,)?
    }
    otherwise {
        $(#[$other_meta:meta])* $other:ident($held:ty) $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub enum $name {
            $(
                #[doc = concat!("[`", stringify!($request), "`].")]
                $variant($request),
            )+
            $($(#[$group_meta])* $group($calls),)+
            $(#[$other_meta])*
            $other($held),
        }

        impl $name {
            /// The ids of the requests it decodes itself, without those of its groups.
            pub const IDS: &[$crate::MessageId] =
                &[$(<$request as $crate::routine::RequestMessage>::ID),+];

            /// Decode a request that passed the generic check, or `None` if neither this enum nor one of its groups has `id`.
            fn decode(
                id: $crate::MessageId,
                message: &$crate::message::Message<'_>,
            ) -> Option<Result<Self, $crate::message::MigError>> {
                match id {
                    $(<$request as $crate::routine::RequestMessage>::ID => Some(
                        <$request as $crate::routine::RequestMessage>::decode(message).map(Self::$variant),
                    ),)+
                    _ => None$(.or_else(|| Some($calls::decode(id, message)?.map(Self::$group))))+,
                }
            }

            #[doc = concat!("The request as the relay forwards it, or `None` for [`", stringify!($name), "::", stringify!($other), "`].")]
            #[must_use]
            pub fn encode(&self) -> Option<Vec<u8>> {
                match self {
                    $(Self::$variant(request) => Some($crate::routine::RequestMessage::encode(request)),)+
                    $(Self::$group(call) => Some(call.encode()),)+
                    Self::$other(_) => None,
                }
            }
        }
    };
}

/// Implement `Field` or `Words` for types that wrap a number or a set of flags, as the [module](self) describes.
macro_rules! wire {
    (newtype Field: $($name:ty),+ $(,)?) => {$(
        impl $crate::body::Field for $name {
            fn from_word(word: u32) -> Self {
                Self($crate::body::Field::from_word(word))
            }
            fn word(self) -> u32 {
                $crate::body::Field::word(self.0)
            }
        }
    )+};

    (bitflags Field: $($name:ty),+ $(,)?) => {$(
        impl $crate::body::Field for $name {
            fn from_word(word: u32) -> Self {
                Self::from_bits_retain(word)
            }
            fn word(self) -> u32 {
                self.bits()
            }
        }
    )+};

    (newtype u64: $($name:ty),+ $(,)?) => {$(
        /// A `u64`: its low word, then its high.
        impl $crate::body::Words for $name {
            const WORDS: usize = <u64 as $crate::body::Words>::WORDS;
            fn read(body: &mut $crate::body::BodyReader<'_>) -> Result<Self, $crate::message::MigError> {
                body.value().map(Self)
            }
            fn write(self, message: $crate::message::MessageBuilder) -> $crate::message::MessageBuilder {
                message.value(self.0)
            }
        }
    )+};
}

pub(crate) use {calls, request, wire};

#[cfg(test)]
mod tests {
    use sugarplum_models::WindowId;

    use crate::body::{List, Name, OutOfLine, OutOfLineList};
    use crate::message::{Message, MessageBuilder, MigError};
    use crate::routine::RequestMessage;

    request! {
        /// A request with a field of most codecs, and two out-of-line regions.
        #[derive(Eq)]
        Everything = 1 {
            /// Words.
            wid: WindowId,
            /// The first region.
            bytes: Vec<u8> as OutOfLine,
            /// A string between the counts of the two regions.
            name: String as Name,
            /// The second region.
            windows: Vec<WindowId> as OutOfLineList,
            /// A list, last.
            list: Vec<u32> as List<2>,
        }
    }

    request! {
        /// A bare header.
        Bare = 2
    }

    fn everything() -> Everything {
        Everything {
            wid: WindowId(7),
            bytes: vec![1, 2, 3],
            name: "abc".to_owned(),
            windows: vec![WindowId(8), WindowId(9)],
            list: vec![5, 6],
        }
    }

    #[test]
    fn fields_are_on_the_wire_in_the_order_of_the_type() {
        let expected = MessageBuilder::request(Everything::ID)
            .region(&[1, 2, 3])
            .region(&[8, 0, 0, 0, 9, 0, 0, 0])
            .ndr()
            .value([7_u32, 3])
            .value([0_u32, 4, u32::from_le_bytes(*b"abc\0")])
            .value(2_u32)
            .value([2_u32, 5, 6])
            .build();
        assert_eq!(everything().encode(), expected);
        let message = Message::parse(&expected).unwrap();
        assert_eq!(Everything::decode(&message), Ok(everything()));
    }

    #[test]
    fn a_request_has_as_many_regions_as_its_codecs() {
        let one = MessageBuilder::request(Everything::ID)
            .region(&[])
            .ndr()
            .build();
        let message = Message::parse(&one).unwrap();
        assert_eq!(Everything::decode(&message), Err(MigError::BadArguments));
    }

    #[test]
    fn a_request_without_fields_is_a_bare_header() {
        let payload = Bare.encode();
        assert_eq!(payload.len(), 24);
        assert_eq!(Bare::decode(&Message::parse(&payload).unwrap()), Ok(Bare));
    }
}
