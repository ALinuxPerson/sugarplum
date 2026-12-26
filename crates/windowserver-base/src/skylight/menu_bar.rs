//! Apple's routines about the menu bar: what an app says about its own, and what it can ask about the bar and its display.

use sugarplum_models::{DisplayUuid, ReturnCode};
use sugarplum_skylight_protocol::menu_bar::{
    CopyActiveMenuBarDisplayIdentifier, GetMenuBarAutohideEnabled,
    GetMenuBarUsesRTLLayoutOnDisplayLegacy, GetRevealedMenuBarBounds,
    GetRevealedMenuBarBoundsReply, InterruptMenuBarReveal, MenuBarCall, MenuBarExists,
    MenuBarExistsReply, MenuBarReply, SetActiveMenuBarDisplayIdentifier, SetMenuBars,
    display_identifier,
};
use sugarplum_skylight_protocol::replies::ArrayReply;

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome, dispatch};
use crate::skylight::refusal::{Reason, Refusal};

pub(super) fn menu_bar_call<B: Backings>(
    call: MenuBarCall,
    cx: &mut Cx<'_, B>,
) -> Result<MenuBarReply, Refusal> {
    dispatch!(call, cx, MenuBarCall => MenuBarReply {
        // These need no connection of the sender's, so their handlers do not ask for one with [`Cx::app`].
        MenuBars,
        AutohideEnabled,
        MenuBarBounds,
        ActiveMenuBarDisplay,
        MenuBarDisplay,
        MenuBarExists,
        UsesRtlLayout,
        // This one's handler begins with [`Cx::app`].
        InterruptMenuBar,
    })
}

impl Handler for SetMenuBars {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server
            .set_menu_bar(cx.client, cx.pid, self.record(), cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

/// The bar never hides.
impl Handler for GetMenuBarAutohideEnabled {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(false)
    }
}

impl Handler for GetRevealedMenuBarBounds {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let known = cx.server.space_type(self.space).is_some();
        Ok(GetRevealedMenuBarBoundsReply {
            bounds: known.then(|| cx.server.menu_bar().rect),
        })
    }
}

/// There is one display, whose menu bar is always the active one.
impl Handler for SetActiveMenuBarDisplayIdentifier {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(
            display = %self.display,
            time_ns = self.time.as_nanos(),
            "SetActiveMenuBarDisplayIdentifier: not acted on"
        );
        Ok(())
    }
}

impl Handler for CopyActiveMenuBarDisplayIdentifier {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(ArrayReply::new(display_identifier(DisplayUuid::MAIN)))
    }
}

/// Provisional: Big Sur keeps this for each login session, and it is false until the session's menu bar is there. Here
/// the server draws a bar from the start.
impl Handler for MenuBarExists {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(MenuBarExistsReply { exists: true })
    }
}

impl Handler for GetMenuBarUsesRTLLayoutOnDisplayLegacy {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let display = self.display.uuid();
        let space = display.and_then(|display| cx.server.current_space(display));
        if space.is_none() {
            return Err(Reason::NoDisplayNamed(self.display).with(ReturnCode::CG_ILLEGAL_ARGUMENT));
        }
        Ok(cx.server.menu_bar().rtl)
    }
}

/// The menu bar never hides, so no animation reveals it that could be interrupted.
impl Handler for InterruptMenuBarReveal {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        tracing::debug!("InterruptMenuBarReveal: nothing to interrupt");
        Ok(())
    }
}
