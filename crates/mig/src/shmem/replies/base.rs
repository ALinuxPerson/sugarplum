//! The macro that declares a reply of shared pages.

/// The reply of a routine that hands out pages.
macro_rules! shmem_reply {
    ($reply:ident { $($field:ident),+ } for $request:ident) => {
        /// The reply: one port descriptor per page, each `MOVE_SEND` as in every recorded reply, and nothing
        /// else (no NDR record and no status).
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $reply {
            $(
                /// The handle of a page's memory object.
                pub $field: PortHandle,
            )+
        }

        impl ReplyMessage for $reply {
            type Request = $request;

            fn encode(&self) -> Vec<u8> {
                let builder = MessageBuilder::reply_to($request::ID);
                $(let builder = builder.port(self.$field, Disposition::MoveSend);)+
                builder.build()
            }
        }
    };
}

pub(super) use shmem_reply;
