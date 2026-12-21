//! The routines that hand out shared memory as port rights, and what is known of the pages.
//!
//! Apple's client maps what these routines return. The server stubs make a memory entry for each page
//! (`mach_make_memory_entry_64`) and reply with the send rights, `MOVE_SEND` in every recorded reply. WindowServer
//! here has the relay own the pages (`sugarplum_protocol`'s memory messages) and names them by handle.
//!
//! Sizes come from the stubs' `mach_make_memory_entry_64` calls, in SkyLight (`_XGetEventShmem`) and CoreDisplay
//! (`_CGXGetDisplayShmem`, `CoreDisplay_CopyRealtimeDisplayInfoShmem`), both 20G1443. What the pages contain is not
//! decoded for any of them: they are handed out zeroed, which is a documented gap and not a layout.

use sugarplum_models::{MemoryAccess, MessageId, PortHandle};

use crate::message::{Disposition, Message, MessageBuilder, MigError};
use crate::routine::{ReplyMessage, RequestMessage};

/// What a page is for, and how big it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    /// `GetEventShmem`'s first page: the scoreboard, mapped read-only by `_CGSScoreboard`. 0x400 bytes.
    EventScoreboard,
    /// `GetEventShmem`'s second page, made for the client's audit token (`WSEventSourceCreateGraphShmem...`):
    /// the event source's graph, read through `_CGSEventSourceShmemCreateFromMemoryEntry`. 0x3c8 bytes.
    EventSource,
    /// `GetDisplayShmem`'s first page: `gDisplayState`. 0x28 bytes.
    DisplayState,
    /// `GetDisplayShmem`'s second page: `gCGXDisplayROInfo`. 0x17800 bytes.
    DisplayReadOnlyInfo,
    /// `GetDisplayShmem`'s third page, from the callbacks table. 0x1781c bytes.
    DisplayCallbacks,
    /// `GetRealtimeDisplayInfoShmem`'s page: the realtime display info. 0x1408 bytes.
    RealtimeDisplayInfo,
    /// `GetRealtimeDisplayDataShmemPort`'s page. Its size is not known: one page, provisional.
    RealtimeDisplayData,
}

impl Page {
    /// The size the server makes the entry with, in bytes, before the kernel rounds it to pages.
    #[must_use]
    pub const fn size(self) -> u32 {
        match self {
            Self::EventScoreboard => 0x400,
            Self::EventSource => 0x3c8,
            Self::DisplayState => 0x28,
            Self::DisplayReadOnlyInfo => 0x1_7800,
            Self::DisplayCallbacks => 0x1_781c,
            Self::RealtimeDisplayInfo => 0x1408,
            Self::RealtimeDisplayData => 0x1000,
        }
    }

    /// How the client may map the page: read-only only where the client is known to map it read-only, read-write
    /// otherwise (a read-only entry cannot be mapped writable, and the client asserts when its map fails). Each
    /// `mach_vm_map` below is in 20G1443's SkyLight; its current and maximum protection are immediates (1 is
    /// `VM_PROT_READ`, 3 is read-write).
    ///
    /// - [`Page::EventScoreboard`]: read-only, `CGSScoreboard` (size 0x400, protection 1).
    /// - [`Page::EventSource`]: read-only, `CGSEventSourceShmemCreateFromMemoryEntry` (0x3c8, 1).
    /// - [`Page::DisplayState`]: **read-write**, `initDisplayState` (0x28, protection 3), which asserts that the map
    ///   succeeds: observed failing under Darling when the entry was read-only.
    /// - [`Page::DisplayReadOnlyInfo`] and [`Page::DisplayCallbacks`]: read-only, `initDisplayState` (0x2f00 and 0x2f1c, 1).
    /// - [`Page::RealtimeDisplayData`]: read-only, `WS::RealtimeDisplayDataMapping::shmem` (0x40, 1).
    /// - [`Page::RealtimeDisplayInfo`]: read-write, the protection the client maps it with is not established: it is
    ///   mapped by CoreDisplay's `CoreDisplay_CopyRealtimeDisplayInfoShmem`, not by anything in SkyLight.
    #[must_use]
    pub const fn access(self) -> MemoryAccess {
        match self {
            Self::DisplayState | Self::RealtimeDisplayInfo => MemoryAccess::ReadWrite,
            Self::EventScoreboard
            | Self::EventSource
            | Self::DisplayReadOnlyInfo
            | Self::DisplayCallbacks
            | Self::RealtimeDisplayData => MemoryAccess::ReadOnly,
        }
    }
}

macro_rules! shmem_request {
    ($(#[$doc:meta])* $name:ident = $id:literal, $reply:ident { $($field:ident),+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name;

        impl RequestMessage for $name {
            const ID: MessageId = MessageId($id);

            fn decode(_: &Message<'_>) -> Result<Self, MigError> {
                Ok(Self)
            }

            fn encode(&self) -> Vec<u8> {
                MessageBuilder::request(Self::ID).build()
            }
        }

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
            type Request = $name;

            fn encode(&self) -> Vec<u8> {
                let builder = MessageBuilder::reply_to($name::ID);
                $(let builder = builder.port(self.$field, Disposition::MoveSend);)+
                builder.build()
            }
        }
    };
}

shmem_request! {
    /// `GetEventShmem` (29806): the event pages, session-wide. A bare 24-byte request. The reply has two
    /// descriptors (52 bytes, 21 of 21): the client maps the first read-only for 0x400 bytes as its scoreboard
    /// (`_CGSScoreboard`) and builds the event source from the second.
    GetEventShmem = 29806,
    GetEventShmemReply { scoreboard, event_source }
}

shmem_request! {
    /// `GetDisplayShmem` (32006): the display pages. A bare 24-byte request. The reply has three descriptors
    /// (64 bytes, 20 of 20): see [`Page`] for what each is.
    GetDisplayShmem = 32006,
    GetDisplayShmemReply { state, read_only_info, callbacks }
}

shmem_request! {
    /// `GetRealtimeDisplayInfoShmem` (29807): the realtime display info page. A bare 24-byte request. The reply
    /// has one descriptor (40 bytes, 17 of 17).
    GetRealtimeDisplayInfoShmem = 29807,
    GetRealtimeDisplayInfoShmemReply { info }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::encode_request;
    use crate::request::{Call, decode};
    use sugarplum_models::PortKind;

    /// Requests and replies of the three routines as Big Sur's WindowServer handled them (recording
    /// `goal27-mig-paired`).
    mod recorded {
        pub(super) const EVENT_SHMEM: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x8f, 0x6c, 0x01, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x6e, 0x74, 0x00, 0x00,
        ];
        pub(super) const EVENT_SHMEM_REPLY: [u8; 52] = [
            0x12, 0x00, 0x00, 0x80, 0x34, 0x00, 0x00, 0x00, 0x8f, 0x6c, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xd2, 0x74, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00,
            0x53, 0x82, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00, 0x1f, 0xc3,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00,
        ];
        pub(super) const DISPLAY_SHMEM: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x23, 0xc3, 0x01, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x7d, 0x00, 0x00,
        ];
        pub(super) const DISPLAY_SHMEM_REPLY: [u8; 64] = [
            0x12, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0x00, 0x23, 0xc3, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x6a, 0x7d, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00,
            0x57, 0x82, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00, 0x93, 0x6c,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00, 0x7b, 0x43, 0x01, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00,
        ];
        pub(super) const REALTIME_INFO_SHMEM: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x27, 0x43, 0x01, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x6f, 0x74, 0x00, 0x00,
        ];
        pub(super) const REALTIME_INFO_SHMEM_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x80, 0x28, 0x00, 0x00, 0x00, 0x27, 0x43, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xd3, 0x74, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x27, 0xc3, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00,
        ];
    }

    #[test]
    fn the_shmem_requests_decode_and_their_replies_are_port_descriptors_only() {
        for (raw, reply, ports) in [
            (
                &recorded::EVENT_SHMEM[..],
                &recorded::EVENT_SHMEM_REPLY[..],
                2,
            ),
            (
                &recorded::DISPLAY_SHMEM[..],
                &recorded::DISPLAY_SHMEM_REPLY[..],
                3,
            ),
            (
                &recorded::REALTIME_INFO_SHMEM[..],
                &recorded::REALTIME_INFO_SHMEM_REPLY[..],
                1,
            ),
        ] {
            let payload =
                encode_request::<()>(raw, |_, _, _| Ok(PortHandle(1)), |_, _, _| unreachable!())
                    .unwrap();
            let id = Message::parse(&payload).unwrap().header.id;
            assert!(matches!(
                decode(PortKind::Session, id, &payload),
                Ok(Call::GetEventShmem(_)
                    | Call::GetDisplayShmem(_)
                    | Call::GetRealtimeDisplayInfoShmem(_))
            ));
            // Ports in the recorded reply: all , with no body after the descriptors.
            let recorded = Message::parse(reply).unwrap();
            assert_eq!(recorded.descriptors.len(), ports);
            assert!(recorded.body.is_empty());
            assert!(recorded.descriptors.iter().all(|d| matches!(
                d,
                crate::message::Descriptor::Port {
                    disposition: Disposition::MoveSend,
                    ..
                }
            )));
        }
    }

    #[test]
    fn the_replies_name_one_handle_per_page_with_move_send() {
        let handles = |n| {
            (0..n)
                .map(|i| PortHandle::memory(i).unwrap())
                .collect::<Vec<_>>()
        };
        let [a, b] = handles(2)[..] else {
            unreachable!()
        };
        let payload = ReplyMessage::encode(&GetEventShmemReply {
            scoreboard: a,
            event_source: b,
        });
        let message = Message::parse(&payload).unwrap();
        assert_eq!(message.header.size, 52);
        assert_eq!(message.header.id, MessageId(29906));
        assert_eq!(message.port(0), Some(a));
        assert_eq!(message.port(1), Some(b));
        let [a, b, c] = handles(3)[..] else {
            unreachable!()
        };
        let payload = ReplyMessage::encode(&GetDisplayShmemReply {
            state: a,
            read_only_info: b,
            callbacks: c,
        });
        assert_eq!(Message::parse(&payload).unwrap().header.size, 64);
        let payload = ReplyMessage::encode(&GetRealtimeDisplayInfoShmemReply { info: a });
        assert_eq!(Message::parse(&payload).unwrap().header.size, 40);
    }

    #[test]
    fn the_page_sizes_are_the_ones_the_stubs_make_entries_with() {
        assert_eq!(Page::EventScoreboard.size(), 0x400);
        assert_eq!(Page::EventSource.size(), 968);
        assert_eq!(Page::DisplayState.size(), 40);
        assert_eq!(Page::DisplayReadOnlyInfo.size(), 96_256);
        assert_eq!(Page::DisplayCallbacks.size(), 96_284);
        assert_eq!(Page::RealtimeDisplayInfo.size(), 5128);
    }
}
