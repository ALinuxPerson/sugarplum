//! Making and releasing windows.

use sugarplum_models::{Desktop, DesktopRect, MemoryAccess, ReturnCode, WindowTags};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::window::{
    CreateWindow, CreateWindowReply, SetWindowIsOneShot, TerminateWindow, WINDOW_STATE_PAGE_SIZE,
};

use crate::limits::MAX_WINDOWS_PER_CONNECTION;
use crate::scene::DEFAULT_COLOR_SPACE;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::{MEMORY_LIMIT, Reason};
use crate::skylight::window::handler::{WindowHandler, on_window, stored};
use crate::skylight::window::helpers::CREATE_FLAGS_WITH_ALPHA;
use crate::{Backings, WindowKey};

/// It succeeds and does nothing for a window that is not the sender's or does not exist.
impl Handler for TerminateWindow {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if cx.server.may_change_window(cx.client, cx.pid, self.wid) {
            cx.server.release_window((cx.pid, self.wid), cx.fx);
            cx.server.tell_clients(cx.fx);
        } else {
            tracing::debug!(
                pid = cx.pid.0,
                wid = self.wid.0,
                "TerminateWindow for no window of the sender's"
            );
        }
        Ok(())
    }
}

/// A window of the sender's, with the page its state goes in.
impl Handler for CreateWindow {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        // The initial shape's unit is not established by the recordings (empty, 1x1 or 1280x24, at 0 0). Its bounds are read as
        // the frame in desktop points.
        let rect = self
            .shape
            .cast_unit::<Desktop>()
            .bounds()
            .map_or_else(DesktopRect::default, DesktopRect::from_box);
        if cx.server.connection_windows(cx.client) >= MAX_WINDOWS_PER_CONNECTION {
            return Err(Reason::Limit("windows per connection").with(ReturnCode::CG_FAILURE));
        }
        let created = cx.server.create_window(cx.client, cx.pid, rect, cx.fx);
        cx.server.tell_clients(cx.fx);
        let wid = created.ok_or(Reason::Limit("window numbers").with(ReturnCode::CG_FAILURE))?;
        // Whether a new window has an alpha channel depends on `CreateWindow`'s flags word. The four recordings hold 80
        // windows: 40 made with 0x94 (has alpha, every one), 8 with 0x20d (no alpha, every one; each app then calls
        // `SetWindowHasAlpha(1)`), and 32 with 0, whose has-alpha nobody asked. No rule over the bits follows from
        // two values, so exactly these two are modelled and any other word keeps the default (no alpha).
        if self.flags == CREATE_FLAGS_WITH_ALPHA {
            cx.server.scene.set_window_opaque((cx.pid, wid), false);
        }
        if self.tags != WindowTags::default() {
            cx.server.set_window_tags((cx.pid, wid), self.tags, false);
        }
        // The window's state page stays read-write: nothing known says the client only reads it (unlike the
        // event and display pages), so it keeps the access the relay always gave.
        let state = cx
            .server
            .new_memory(
                cx.client,
                WINDOW_STATE_PAGE_SIZE,
                MemoryAccess::ReadWrite,
                cx.fx,
            )
            .ok_or(MEMORY_LIMIT.with(MigError::BadArguments))?;
        if let Some(win) = cx.server.scene.get_mut((cx.pid, wid)) {
            win.state_page = Some(state);
        }
        Ok(CreateWindowReply {
            state,
            wid,
            connection: cx.client,
            unknown: 0x3_0007,
            one: 1,
            color_space: DEFAULT_COLOR_SPACE,
        })
    }
}

stored! {
    SetWindowIsOneShot => |held, sent| held.one_shot = sent.one_shot;
}
