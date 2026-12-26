//! The macros that declare messages: `request!` for one routine's request, `reply!` for a reply of a fixed size, `calls!`
//! for the enums of a group's requests and of their replies, and `wire!` for the types of fields that only wrap a number or a
//! set of flags.
//!
//! # `request!`
//!
//! The type of a request and its [`RequestMessage`](crate::routine::RequestMessage).
//!
//! ```text
//! request! {
//!     /// `GetKeyFocusProcess` (29339): which process has the keyboard.
//!     ///
//!     /// - **Reply:** [`GetKeyFocusProcessReply`](super::GetKeyFocusProcessReply).
//!     /// - **Samples:** 45.
//!     GetKeyFocusProcess = 29339 -> GetKeyFocusProcessReply
//! }
//! request! {
//!     /// `SetWindowProperty` (29248): ...
//!     SetWindowProperty = 29248 -> () {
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
//! - The type after the arrow is what the routine sends back when it was carried out, its
//!   [`Reply`](crate::routine::RequestMessage::Reply): `()` for a status alone, `bool` for a status and a boolean, a type
//!   that several routines share, such as `ArrayReply<Self>`, or the routine's own.
//! - Without braces the request is a bare header, and the type a unit struct.
//! - The fields are in the order of the wire, which is what the message is read and written by. Out-of-line regions are in the
//!   order of their descriptors, and each is a field where its count is in the body.
//! - `as` names the [`Codec`](crate::body::Codec) that reads and writes a field. Without it the field is
//!   [`Plain`](crate::body::Plain): a type that is a fixed number of words.
//! - The documentation and attributes go to the type or field they are on. `docs/RUST_STYLE.md` sets the shape of a message's
//!   documentation, and `scripts/check-mig-docs.py` checks it. A type with fields is `Clone`, `Debug` and
//!   `PartialEq`, and takes the traits that only some requests can have from a `#[derive(Copy, Eq)]` of its own. A bare
//!   request is `Copy` and `Eq` too.
//!
//! The decoder follows the rules in [`crate::body`]: the descriptors are checked first, then the fields are read, and the
//! message must end where they do. A request that needs more than its codecs, such as another error for a region it cannot
//! read, implements `RequestMessage` by hand.
//!
//! # `reply!`
//!
//! The type of a reply and its [`ReplyMessage`](crate::routine::ReplyMessage).
//!
//! ```text
//! reply! {
//!     /// The reply to [`CreateWindow`](super::CreateWindow): the new window and a memory entry with its state.
//!     ///
//!     /// - **Layout:** 68 bytes, complex: ...
//!     CreateWindowReply for CreateWindow, 68 bytes
//!     ports {
//!         /// The memory entry.
//!         state: MoveSend,
//!     }
//!     body {
//!         /// The new window.
//!         wid: WindowId,
//!         // ...
//!     }
//! }
//! reply! {
//!     /// The reply to `NewConnectionPort`: ...
//!     NewConnectionPortReply for NewConnectionPort, 52 bytes
//!     fixed ports { CONNECTION: MakeSend }
//!     body {
//!         /// The connection id.
//!         cid: ConnectionId,
//!     }
//! }
//! reply! {
//!     /// The reply to `GetDebugOptions`: ...
//!     GetDebugOptionsReply for GetDebugOptions, 40 bytes
//!     status body {
//!         /// The option bits.
//!         options: Word,
//!     }
//! }
//! ```
//!
//! Every section is optional, and they are in this order, which is the order of the wire:
//!
//! - `fixed ports` are the constants of [`PortHandle`](sugarplum_models::PortHandle) that every such reply sends. They are not
//!   fields.
//! - `ports` are fields that hold a `PortHandle`. Both kinds name their [`Disposition`].
//! - `body` is the NDR record, then the fields, each a type that is a fixed number of [`Words`](crate::body::Words).
//!   `status body` has a status of success between the two. A reply without a body has no NDR record either.
//!
//! The size is that of the message, and is checked when this compiles. The type is `Copy` and `Eq`. A reply that is not a
//! fixed sequence of words, or whose status can be another, implements `ReplyMessage` by hand.
//!
//! # `calls!`
//!
//! An enum with a variant for each request, declared by `request!` or by hand, and one with the reply to each of them.
//!
//! ```text
//! calls! {
//!     /// A decoded request of a window's backing.
//!     BackingCall -> BackingReply {
//!         Info(GetWindowBackingInfo),
//!         Flush(FlushRegion),
//!     }
//! }
//! ```
//!
//! The enum of the requests has the ids it decodes as `IDS`, a `decode` that is `None` for any other id, and an `encode`. A
//! variant's documentation is a link to its request.
//!
//! The enum of the replies has the same variants. Each holds what its request declares as its
//! [`Reply`](crate::routine::RequestMessage::Reply), and `payload` is the message that is sent, or `None` for a routine that
//! sends none. So many variants hold a `()` or a `bool`, and the variant is what says which request it answers.
//!
//! `request::Call`, which has every request, takes two more blocks: `groups` are variants that hold another
//! such enum, tried in order for an id that none of its own requests has, and `otherwise` is the variant for a request that
//! is not decoded. `decode` never returns that one, and `encode` is `None` for it. The enum of the replies has the groups
//! too, each with the group's enum of replies, and nothing for `otherwise`: a routine that is not decoded has no reply but an
//! error.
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

use crate::message::{Disposition, HEADER_LEN, NdrRecord};

/// Declare a request, as the [`macros`](crate::macros) module describes.
#[macro_export]
macro_rules! request {
    // The codec of a field, which is `Plain` if none is named.
    (@codec) => { $crate::body::Plain };
    (@codec $codec:ty) => { $codec };

    ($(#[$meta:meta])* $name:ident = $id:literal -> $reply:ty) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name;

        impl $crate::routine::RequestMessage for $name {
            const ID: $crate::MessageId = $crate::MessageId($id);
            type Reply = $reply;

            fn decode(_: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                Ok(Self)
            }

            fn encode(&self) -> Vec<u8> {
                $crate::message::MessageBuilder::request(Self::ID).build()
            }
        }
    };

    ($(#[$meta:meta])* $name:ident = $id:literal -> $reply:ty {
        $($(#[$field_meta:meta])* $field:ident: $ty:ty $(as $codec:ty)?),+ $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name {
            $($(#[$field_meta])* pub $field: $ty,)+
        }

        impl $crate::routine::RequestMessage for $name {
            const ID: $crate::MessageId = $crate::MessageId($id);
            type Reply = $reply;

            fn decode(message: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                let regions = [$(
                    <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::REGIONS
                ),+];
                let mut body = $crate::body::BodyReader::with_regions(message, regions.iter().sum())?;
                let request = Self {$(
                    $field: <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::read(&mut body)?,
                )+};
                body.finish()?;
                Ok(request)
            }

            fn encode(&self) -> Vec<u8> {
                let message = $crate::message::MessageBuilder::request(Self::ID).ndr();
                $(let message = <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::write(
                    &self.$field,
                    message,
                );)+
                message.build()
            }
        }
    };
}

/// Declare a reply of a fixed size, as the [`macros`](crate::macros) module describes.
#[macro_export]
macro_rules! reply {
    ($(#[$meta:meta])* $name:ident for $request:ident, $size:literal bytes
        $(fixed ports { $($handle:ident: $handle_disposition:ident),+ $(,)? })?
        $(ports { $($(#[$port_meta:meta])* $port:ident: $port_disposition:ident),+ $(,)? })?
        $(body { $($(#[$field_meta:meta])* $field:ident: $ty:ty),+ $(,)? })?
        $(status body { $($(#[$result_meta:meta])* $result:ident: $result_ty:ty),+ $(,)? })?
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name {
            $($($(#[$port_meta])* pub $port: $crate::PortHandle,)+)?
            $($($(#[$field_meta])* pub $field: $ty,)+)?
            $($($(#[$result_meta])* pub $result: $result_ty,)+)?
        }

        const _: () = assert!(
            $size == $crate::macros::reply_size(
                &[
                    $($($crate::message::Disposition::$handle_disposition,)+)?
                    $($($crate::message::Disposition::$port_disposition,)+)?
                ],
                &[
                    $($(<$ty as $crate::body::Words>::WORDS,)+)?
                    $(
                        <i32 as $crate::body::Words>::WORDS,
                        $(<$result_ty as $crate::body::Words>::WORDS,)+
                    )?
                ],
            )
        );

        impl $crate::routine::ReplyMessage for $name {
            type Request = $request;

            fn encode(&self) -> Vec<u8> {
                $crate::message::MessageBuilder::reply_to(
                    <$request as $crate::routine::RequestMessage>::ID,
                )
                $($(.port(
                    $crate::PortHandle::$handle,
                    $crate::message::Disposition::$handle_disposition,
                ))+)?
                $($(.port(self.$port, $crate::message::Disposition::$port_disposition))+)?
                $(.ndr()$(.value(self.$field))+)?
                $(.ndr().value($crate::ReturnCode::SUCCESS.0)$(.value(self.$result))+)?
                .build()
            }
        }
    };
}

/// The size of a message with these ports, and an NDR record and fields of these many words if there are any fields.
#[must_use]
pub const fn reply_size(ports: &[Disposition], fields: &[usize]) -> usize {
    let mut size = HEADER_LEN;
    if !ports.is_empty() {
        // The number of descriptors, then 12 bytes for each.
        size += 4 + 12 * ports.len();
    }
    if !fields.is_empty() {
        size += size_of::<NdrRecord>();
    }
    let mut index = 0;
    while index < fields.len() {
        size += 4 * fields[index];
        index += 1;
    }
    size
}

/// Declare the enums of a list of requests and of their replies, as the [`macros`](crate::macros) module describes.
#[macro_export]
macro_rules! calls {
    ($(#[$meta:meta])* $name:ident -> $replies:ident {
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

        #[doc = concat!("What the requests of [`", stringify!($name), "`] are answered with when they were carried out.")]
        #[derive(Clone, Debug, PartialEq)]
        pub enum $replies {
            $(
                #[doc = concat!("The reply to [`", stringify!($request), "`].")]
                $variant(<$request as $crate::routine::RequestMessage>::Reply),
            )+
        }

        impl $replies {
            /// The reply payload, or `None` if there is no reply.
            #[must_use]
            pub fn payload(&self) -> Option<Vec<u8>> {
                match self {
                    $(Self::$variant(reply) => $crate::routine::Reply::<$request>::payload(reply),)+
                }
            }
        }
    };

    ($(#[$meta:meta])* $name:ident -> $replies:ident {
        $($variant:ident($request:ident)),+ $(,)?
    }
    groups {
        $($(#[$group_meta:meta])* $group:ident($calls:ident -> $group_replies:ident)),+ $(,)?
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

        #[doc = concat!("What the requests of [`", stringify!($name), "`] are answered with when they were carried out.")]
        #[derive(Clone, Debug, PartialEq)]
        pub enum $replies {
            $(
                #[doc = concat!("The reply to [`", stringify!($request), "`].")]
                $variant(<$request as $crate::routine::RequestMessage>::Reply),
            )+
            $(
                #[doc = concat!("A reply of [`", stringify!($group_replies), "`].")]
                $group($group_replies),
            )+
        }

        impl $replies {
            /// The reply payload, or `None` if there is no reply.
            #[must_use]
            pub fn payload(&self) -> Option<Vec<u8>> {
                match self {
                    $(Self::$variant(reply) => $crate::routine::Reply::<$request>::payload(reply),)+
                    $(Self::$group(reply) => reply.payload(),)+
                }
            }
        }
    };
}

/// Implement `Field` or `Words` for types that wrap a number or a set of flags, as the [`macros`](crate::macros) module
/// describes.
#[macro_export]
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

#[cfg(test)]
mod tests {
    use sugarplum_models::{PortHandle, WindowId};

    use crate::body::{List, Name, OutOfLine, OutOfLineList};
    use crate::message::{Message, MessageBuilder, MigError};
    use crate::replies::NoReply;
    use crate::routine::{Reply, ReplyMessage, RequestMessage};

    request! {
        /// A request with a field of most codecs, and two out-of-line regions.
        #[derive(Eq)]
        Everything = 1 -> () {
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
        Bare = 2 -> ()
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

    reply! {
        /// A reply with both kinds of ports, and fields of one word and of two.
        PortsReply for Bare, 84 bytes
        fixed ports { SESSION: MakeSend }
        ports {
            /// The first port.
            first: MoveSend,
            /// The second.
            second: CopySend,
        }
        body {
            /// Two words.
            long: u64,
            /// One word.
            wid: WindowId,
        }
    }

    reply! {
        /// A reply with a status.
        ResultReply for Bare, 44 bytes
        status body {
            /// One word.
            wid: WindowId,
            /// One byte and its padding.
            flag: bool,
        }
    }

    reply! {
        /// A reply that is only a port.
        PortReply for Bare, 40 bytes
        ports {
            /// The port.
            port: MoveSend,
        }
    }

    #[test]
    fn a_reply_has_its_ports_the_ndr_record_and_its_fields_in_order() {
        let reply = PortsReply {
            first: PortHandle(7),
            second: PortHandle(8),
            long: 0x4_0000_0003,
            wid: WindowId(5),
        };
        #[rustfmt::skip]
        let expected = [
            0x8000_0000, 84, 0, 0, 0, 102, 3,
            0xffff_fffe, 0, 0x14_0000,
            7, 0, 0x11_0000,
            8, 0, 0x13_0000,
            0, 1, 3, 4, 5,
        ];
        assert_eq!(reply.encode(), expected.map(u32::to_le_bytes).concat());
    }

    #[test]
    fn plain_types_are_replies() {
        let payload = |words: &[u32]| -> Option<Vec<u8>> {
            Some(words.iter().flat_map(|word| word.to_le_bytes()).collect())
        };
        let status = [0, 36, 0, 0, 0, 102, 0, 1, 0];
        assert_eq!(Reply::<Bare>::payload(&()), payload(&status));
        // The three bytes after the boolean are 0.
        let yes = [0, 40, 0, 0, 0, 102, 0, 1, 0, 1];
        assert_eq!(Reply::<Bare>::payload(&true), payload(&yes));
        let no = [0, 40, 0, 0, 0, 102, 0, 1, 0, 0];
        assert_eq!(Reply::<Bare>::payload(&false), payload(&no));
        assert_eq!(Reply::<Bare>::payload(&NoReply), None);
        let port = PortReply {
            port: PortHandle(7),
        };
        assert_eq!(port.payload(), Some(port.encode()));
    }

    request! {
        /// A request that is answered with a boolean.
        Question = 3 -> bool
    }

    request! {
        /// A request that is not answered.
        Silent = 4 -> NoReply
    }

    request! {
        /// A request with a reply of its own.
        Port = 5 -> PortOfReply
    }

    reply! {
        /// The reply to it.
        PortOfReply for Port, 40 bytes
        ports {
            /// The port.
            port: MoveSend,
        }
    }

    calls! {
        /// Requests with each kind of reply.
        GroupCall -> GroupReply {
            Question(Question),
            Silent(Silent),
            Port(Port),
        }
    }

    calls! {
        /// A request, and the others in a group.
        AnyCall -> AnyReply {
            Bare(Bare),
        }
        groups {
            /// The others.
            Group(GroupCall -> GroupReply),
        }
        otherwise {
            /// None of them.
            Other(u32),
        }
    }

    #[test]
    fn the_reply_to_a_call_is_that_of_its_request() {
        assert_eq!(AnyReply::Bare(()).payload(), Reply::<Bare>::payload(&()));
        let yes = GroupReply::Question(true);
        assert_eq!(yes.payload(), Reply::<Question>::payload(&true));
        // The message id tells the replies of two requests apart that hold the same.
        assert_ne!(yes.payload(), Reply::<Bare>::payload(&true));
        assert_eq!(GroupReply::Silent(NoReply).payload(), None);
        let port = PortOfReply {
            port: PortHandle(7),
        };
        assert_eq!(GroupReply::Port(port).payload(), Some(port.encode()));
        for reply in [yes, GroupReply::Silent(NoReply), GroupReply::Port(port)] {
            let payload = reply.payload();
            assert_eq!(AnyReply::Group(reply).payload(), payload);
        }
    }

    #[test]
    fn a_call_is_decoded_by_the_enum_or_by_its_group() {
        assert_eq!(AnyCall::IDS, [Bare::ID]);
        assert_eq!(GroupCall::IDS, [Question::ID, Silent::ID, Port::ID]);
        for (id, bytes, call) in [
            (Bare::ID, Bare.encode(), AnyCall::Bare(Bare)),
            (
                Port::ID,
                Port.encode(),
                AnyCall::Group(GroupCall::Port(Port)),
            ),
        ] {
            let message = Message::parse(&bytes).unwrap();
            assert_eq!(AnyCall::decode(id, &message), Some(Ok(call.clone())));
            assert_eq!(call.encode(), Some(bytes));
        }
        let bare = Bare.encode();
        let message = Message::parse(&bare).unwrap();
        assert_eq!(AnyCall::decode(Everything::ID, &message), None);
        assert_eq!(AnyCall::Other(1).encode(), None);
    }

    #[test]
    fn a_status_is_between_the_ndr_record_and_the_fields() {
        let reply = ResultReply {
            wid: WindowId(5),
            flag: true,
        };
        let expected = [0, 44, 0, 0, 0, 102, 0, 1, 0, 5, 1];
        assert_eq!(reply.encode(), expected.map(u32::to_le_bytes).concat());
    }

    #[test]
    fn a_reply_without_a_body_has_no_ndr_record() {
        let reply = PortReply {
            port: PortHandle(7),
        };
        let expected = [0x8000_0000, 40, 0, 0, 0, 102, 1, 7, 0, 0x11_0000];
        assert_eq!(reply.encode(), expected.map(u32::to_le_bytes).concat());
    }
}
