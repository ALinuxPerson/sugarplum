//! The names of cursors. The compositor draws the cursor and picks its shape itself, so a cursor's pixels are not kept and
//! making one current changes nothing on screen.

use sugarplum_models::{ConnectionId, ReturnCode};
use sugarplum_skylight_protocol::connection::{RegisterCursorImages, RegisterCursorImagesReply};
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_windowserver_base::Backings;

use crate::MachWindowServer;
use crate::limits::{MAX_CURSORS_PER_CONNECTION, MAX_SESSION_CURSORS};

/// The cursor names registered before any client registers one: the ones the recordings asked about and always found (16 and
/// 4 replies). `com.apple.cursor.34`, found in 1 of 4, is not among them: TextEdit registers it itself where it is not found
/// (`RegisterCursorImages`), and the one time it was found is in the recording made minutes after another TextEdit had.
const SYSTEM_CURSORS: [&str; 2] = [
    "com.apple.coregraphics.Arrow",
    "com.apple.coregraphics.IBeam",
];

impl<B: Backings> MachWindowServer<B> {
    /// Whether a connection can use a cursor by this name: one of its own, of the session's or of the system's.
    pub(super) fn knows_cursor(&self, client: ConnectionId, name: &str) -> bool {
        let own = self.clients.mach(client).map(|mach| &mach.cursors);
        own.is_some_and(|own| own.contains(name))
            || self.session.cursors.contains(name)
            || SYSTEM_CURSORS.contains(&name)
    }

    /// `RegisterCursorImages`: keep the name. One that is registered already stays so, as on Big Sur, where the new cursor
    /// replaces the old. The seed is counted here for the cursors that are taken at once. It is not written to the scoreboard,
    /// so an app that compares the two finds that its cursor is not the current one, and sets it again.
    pub(super) fn register_cursor(
        &mut self,
        client: ConnectionId,
        request: RegisterCursorImages,
    ) -> Vec<u8> {
        let RegisterCursorImages {
            name,
            for_session,
            make_current,
            ..
        } = request;
        let refused = status_reply(RegisterCursorImages::ID, ReturnCode::CG_FAILURE);
        let Some(mach) = self.clients.mach_mut(client) else {
            return refused;
        };
        let (names, max) = if for_session {
            (&mut self.session.cursors, MAX_SESSION_CURSORS)
        } else {
            (&mut mach.cursors, MAX_CURSORS_PER_CONNECTION)
        };
        if names.len() >= max && !name.is_empty() && !names.contains(&name) {
            peer_warn!(
                self,
                client,
                "cursor limit",
                cid = client.0,
                "cursor refused: over a limit"
            );
            return refused;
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
            mach.current_cursor = Some(name).filter(|name| !name.is_empty());
            self.session.cursor_seed.0 = self.session.cursor_seed.0.wrapping_add(1);
        }
        ReplyMessage::encode(&RegisterCursorImagesReply {
            seed: self.session.cursor_seed,
        })
    }
}
