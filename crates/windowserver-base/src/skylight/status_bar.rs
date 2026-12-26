//! Apple's routines about the menu bar and its status items.

pub(super) mod helpers;

use sugarplum_models::{AppearanceTheme, DisplayUuid, ReturnCode, WindowId};
use sugarplum_skylight_protocol::connection::bool_reply;
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::session::ArrayReply;
use sugarplum_skylight_protocol::status_bar::{
    CopySystemStatusBarMetrics, GetMenuBarUsesRTLLayoutOnDisplayLegacy, MenuBarExistsReply,
    PreferredPositionReply, StatusBarCall, SystemStatusBarGetWindowPreferredPosition,
    status_bar_metrics,
};

use crate::skylight::helpers::{Answer, reply};
use crate::{Backings, WindowServer};

impl<B: Backings> WindowServer<B> {
    pub(crate) fn status_bar_call(&self, call: &StatusBarCall) -> Answer {
        reply(match call {
            StatusBarCall::PreferredPosition(request) => self.preferred_position(request.wid),
            // Provisional: Big Sur keeps this for each login session, and it is false until the session's menu bar is there. Here
            // the server draws a bar from the start.
            StatusBarCall::MenuBarExists(_) => {
                ReplyMessage::encode(&MenuBarExistsReply { exists: true })
            }
            StatusBarCall::UsesRtlLayout(request) => {
                let known = request
                    .display
                    .uuid()
                    .and_then(|display| self.current_space(display));
                if known.is_none() {
                    let id = GetMenuBarUsesRTLLayoutOnDisplayLegacy::ID;
                    return reply(status_reply(id, ReturnCode::CG_ILLEGAL_ARGUMENT));
                }
                bool_reply::<GetMenuBarUsesRTLLayoutOnDisplayLegacy>(self.menu_bar().rtl)
            }
            // Provisional: there is one display, and one appearance until this server has a dark one.
            StatusBarCall::Metrics(_) => {
                let light = AppearanceTheme::LIGHT;
                ReplyMessage::encode(&ArrayReply::<CopySystemStatusBarMetrics>::new(
                    status_bar_metrics(DisplayUuid::MAIN, &[light], light),
                ))
            }
        })
    }

    /// `SystemStatusBarGetWindowPreferredPosition`: as the item was registered with it.
    fn preferred_position(&self, wid: WindowId) -> Vec<u8> {
        let item = self
            .find_window(wid)
            .and_then(|win| self.status_item(win.key()));
        item.map_or_else(
            || {
                status_reply(
                    SystemStatusBarGetWindowPreferredPosition::ID,
                    ReturnCode::CG_ILLEGAL_ARGUMENT,
                )
            },
            |item| {
                ReplyMessage::encode(&PreferredPositionReply {
                    position: item.preferred_position,
                })
            },
        )
    }
}
