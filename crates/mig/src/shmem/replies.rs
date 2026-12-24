//! The replies that hand out shared pages.

mod base;

use sugarplum_models::PortHandle;

use super::requests::{GetDisplayShmem, GetEventShmem, GetRealtimeDisplayInfoShmem};
use crate::message::{Disposition, MessageBuilder};
use crate::routine::{ReplyMessage, RequestMessage};

use base::shmem_reply;

shmem_reply!(GetEventShmemReply { scoreboard, event_source } for GetEventShmem);

shmem_reply!(GetDisplayShmemReply { state, read_only_info, callbacks } for GetDisplayShmem);

shmem_reply!(GetRealtimeDisplayInfoShmemReply { info } for GetRealtimeDisplayInfoShmem);
