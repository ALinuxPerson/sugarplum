//! The names of cursors. The compositor draws the cursor and picks its shape itself, so a cursor's pixels are not kept and
//! making one current changes nothing on screen.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::connection::{
    ForceWaitCursorActive, GetCursorScale, GetCursorScaleReply, IsCursorRegistered, ObscureCursor,
    RegisterCursorImages, RegisterCursorImagesReply, SetRegisteredCursor, ShowCursor,
};

use crate::Backings;
use crate::limits::{MAX_CURSORS_PER_CONNECTION, MAX_SESSION_CURSORS};
use crate::skylight::connection::helpers::stored_on_connection;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;

/// No connection can hide the cursor, so there is no hide to undo.
impl Handler for ShowCursor {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(
            cid = self.cid.0,
            force = self.force,
            "ShowCursor: not acted on"
        );
        Ok(())
    }
}

impl Handler for ObscureCursor {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let pid = cx.server.pid_of(self.cid);
        let pid =
            pid.ok_or(Reason::NoConnection(self.cid).with(ReturnCode::CG_ILLEGAL_ARGUMENT))?;
        let hidden = cx.server.obscure_cursor(pid);
        tracing::debug!(pid = pid.0, hidden, "ObscureCursor");
        cx.fx.redraw |= hidden;
        Ok(())
    }
}

/// The compositor draws the cursor, and has no wait cursor.
impl Handler for ForceWaitCursorActive {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        tracing::debug!(active = self.active, "ForceWaitCursorActive: not acted on");
        Ok(())
    }
}

impl Handler for IsCursorRegistered {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        Ok(cx.server.knows_cursor(cx.client, &self.name))
    }
}

/// Keep the name. One that is registered already stays so, as on Big Sur, where the new cursor replaces the old. The seed is
/// counted here for the cursors that are taken at once. It is not written to the scoreboard, so an app that compares the two
/// finds that its cursor is not the current one, and sets it again.
impl Handler for RegisterCursorImages {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let client = cx.client;
        cx.app()?;
        let Self {
            name,
            for_session,
            make_current,
            ..
        } = self;
        let (names, max) = if for_session {
            (&mut cx.server.cursors.names, MAX_SESSION_CURSORS)
        } else {
            (&mut cx.app()?.cursors, MAX_CURSORS_PER_CONNECTION)
        };
        if names.len() >= max && !name.is_empty() && !names.contains(&name) {
            return Err(Reason::CursorLimit.with(ReturnCode::CG_FAILURE));
        }
        tracing::debug!(
            cid = client.0,
            name,
            for_session,
            make_current,
            "cursor registered"
        );
        if !name.is_empty() {
            names.insert(name.clone());
        }
        if make_current {
            cx.app()?.current_cursor = Some(name).filter(|name| !name.is_empty());
            cx.server.cursors.count_taken();
        }
        Ok(RegisterCursorImagesReply {
            seed: cx.server.cursors.seed,
        })
    }
}

/// The compositor draws the cursor at one size.
impl Handler for GetCursorScale {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        Ok(GetCursorScaleReply { scale: 1.0 })
    }
}

stored_on_connection! {
    SetRegisteredCursor => |app, sent| app.current_cursor = Some(sent.name);
}
