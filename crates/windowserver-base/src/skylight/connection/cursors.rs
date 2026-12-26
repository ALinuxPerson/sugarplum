//! The names of cursors. The compositor draws the cursor and picks its shape itself, so a cursor's pixels are not kept and
//! making one current changes nothing on screen.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::connection::{RegisterCursorImages, RegisterCursorImagesReply};
use sugarplum_skylight_protocol::message::MigError;

use crate::Backings;
use crate::limits::{MAX_CURSORS_PER_CONNECTION, MAX_SESSION_CURSORS};
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

/// Keep the name. One that is registered already stays so, as on Big Sur, where the new cursor replaces the old. The seed is
/// counted here for the cursors that are taken at once. It is not written to the scoreboard, so an app that compares the two
/// finds that its cursor is not the current one, and sets it again.
impl Handler for RegisterCursorImages {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.server.connections.app_mut(cx.client);
        let app = app.ok_or(MigError::BadArguments)?;
        let Self {
            name,
            for_session,
            make_current,
            ..
        } = self;
        let (names, max) = if for_session {
            (&mut cx.server.session.cursors, MAX_SESSION_CURSORS)
        } else {
            (&mut app.cursors, MAX_CURSORS_PER_CONNECTION)
        };
        if names.len() >= max && !name.is_empty() && !names.contains(&name) {
            peer_warn!(
                cx.server,
                cx.client,
                "cursor limit",
                cid = cx.client.0,
                "cursor refused: over a limit"
            );
            return Err(ReturnCode::CG_FAILURE.into());
        }
        tracing::debug!(
            cid = cx.client.0,
            name,
            for_session,
            make_current,
            "cursor registered"
        );
        if !name.is_empty() {
            names.insert(name.clone());
        }
        let seed = &mut cx.server.session.cursor_seed;
        if make_current {
            app.current_cursor = Some(name).filter(|name| !name.is_empty());
            seed.0 = seed.0.wrapping_add(1);
        }
        Ok(RegisterCursorImagesReply { seed: *seed })
    }
}
