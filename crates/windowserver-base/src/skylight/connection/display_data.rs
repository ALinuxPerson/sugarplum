//! The page of realtime display data.

use sugarplum_skylight_protocol::connection::{
    GetRealtimeDisplayDataShmemPort, GetRealtimeDisplayDataShmemPortReply,
};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::shmem::Page;

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::MEMORY_LIMIT;

/// The process's page of realtime display data.
impl Handler for GetRealtimeDisplayDataShmemPort {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let page = cx
            .server
            .page(cx.client, cx.pid, Page::RealtimeDisplayData, cx.fx)
            .ok_or(MEMORY_LIMIT.with(MigError::BadArguments))?;
        Ok(GetRealtimeDisplayDataShmemPortReply { page })
    }
}
