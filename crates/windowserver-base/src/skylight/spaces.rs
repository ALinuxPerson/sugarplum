//! Apple's routines about Spaces, answered from the session's Spaces model and its windows.

use euclid::Box2D;
use sugarplum_models::{
    ConnectionId, DisplayUuid, ReturnCode, SpaceId, SpaceMask, WindowId, WindowLevel, WindowTags,
};
use sugarplum_skylight_protocol::fields::DisplayIdentifier;
use sugarplum_skylight_protocol::formats::region::Region;
use sugarplum_skylight_protocol::replies::ArrayReply;
use sugarplum_skylight_protocol::spaces::{
    AddWindowsToSpaces, CopyActiveMenuBarDisplayIdentifier, CopyManagedDisplaySpaces,
    CopyWindowsWithOptionsAndTags, GetRevealedMenuBarBounds, GetRevealedMenuBarBoundsReply,
    ManagedDisplayCurrentSpaceAllowsWindow, ManagedDisplayGetCurrentSpace,
    ManagedDisplayGetCurrentSpaceReply, ManagedDisplaySetRoleWindow, ManagedSpace, NewSpace,
    NewSpaceType, ReassociateWindowsSpacesByGeometry, SetActiveMenuBarDisplayIdentifier,
    SetNotificationConnectionForWorkspaces, SetPreferencesForWorkspaces, ShowSpaces, SpaceCall,
    SpaceCopyManagedShape, SpaceCopyName, SpaceCopyNameReply, SpaceCreate, SpaceCreateOptions,
    SpaceCreateReply, SpaceDestroy, SpaceGetType, SpaceGetTypeReply, WindowListOptions,
    display_identifier, managed_displays,
};

use crate::limits::{MAX_PROPERTY_BYTES, MAX_SPACES_PER_CONNECTION};
use crate::skylight::handler::{Answer, Cx, Handler, Outcome, run};
use crate::{Backings, SpaceRecord, Window};

pub(super) fn space_call<B: Backings>(call: SpaceCall, cx: &mut Cx<'_, B>) -> Option<Vec<u8>> {
    match call {
        SpaceCall::Name(request) => run(request, cx),
        SpaceCall::Type(request) => run(request, cx),
        SpaceCall::ManagedShape(request) => run(request, cx),
        SpaceCall::Current(request) => run(request, cx),
        SpaceCall::AllowsWindow(request) => run(request, cx),
        SpaceCall::MenuBarBounds(request) => run(request, cx),
        SpaceCall::ActiveMenuBarDisplay(request) => run(request, cx),
        SpaceCall::ReassociateWindows(request) => run(request, cx),
        SpaceCall::RoleWindow(request) => run(request, cx),
        SpaceCall::Windows(request) => run(request, cx),
        SpaceCall::Create(request) => run(request, cx),
        SpaceCall::Destroy(request) => run(request, cx),
        SpaceCall::Show(request) => run(request, cx),
        SpaceCall::AddWindows(request) => run(request, cx),
        SpaceCall::ManagedDisplays(request) => run(request, cx),
        SpaceCall::MenuBarDisplay(request) => run(request, cx),
        SpaceCall::Preferences(request) => run(request, cx),
        SpaceCall::NotificationConnection(request) => run(request, cx),
    }
}

impl Handler for SpaceCopyName {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let name = cx.server.space_name(self.space);
        let name = name.ok_or(ReturnCode::CG_INVALID_OPERATION)?.to_owned();
        Ok(SpaceCopyNameReply { name })
    }
}

impl Handler for SpaceGetType {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let kind = cx.server.space_type(self.space);
        Ok(SpaceGetTypeReply {
            kind: kind.ok_or(ReturnCode::CG_INVALID_OPERATION)?,
        })
    }
}

/// There is one display, and it shows every Space.
impl Handler for SpaceCopyManagedShape {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if cx.server.space_type(self.space).is_none() {
            return Err(ReturnCode::CG_INVALID_OPERATION);
        }
        let display = Box2D::from_size(cx.server.desktop().to_i32());
        let region = Region::from_box(display);
        Ok(ArrayReply::new(region.encode()))
    }
}

impl Handler for ManagedDisplayGetCurrentSpace {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let space = cx.server.current_space(self.display);
        Ok(ManagedDisplayGetCurrentSpaceReply {
            space: space.ok_or(ReturnCode::CG_ILLEGAL_ARGUMENT)?,
        })
    }
}

/// Provisional for a window with tag bit 42, for which Apple's server has rules that are not read: a user Space allows
/// every other one.
impl Handler for ManagedDisplayCurrentSpaceAllowsWindow {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if cx.server.find_window(self.wid).is_none() {
            return Err(ReturnCode::CG_ILLEGAL_ARGUMENT);
        }
        if cx.server.current_space(self.display).is_none() {
            return Err(ReturnCode::CG_FAILURE);
        }
        Ok(true)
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

/// A window is in the current Space of the only display wherever it is, so there is no other to put it in.
impl Handler for ReassociateWindowsSpacesByGeometry {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(
            windows = self.windows.len(),
            "ReassociateWindowsSpacesByGeometry: nothing to change"
        );
        Ok(())
    }
}

/// The status is 0 for a request that changes nothing too, as on Big Sur.
impl Handler for ManagedDisplaySetRoleWindow {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        // An empty text is the display that the window is on, so it names none without a window.
        let display = match &self.display {
            DisplayIdentifier::Other(text) if text.is_empty() => {
                (self.wid != WindowId::NONE).then_some(DisplayUuid::MAIN)
            }
            identifier => identifier.uuid(),
        };
        let set =
            display.is_some_and(|display| cx.server.set_role_window(display, self.role, self.wid));
        tracing::debug!(
            display = %self.display,
            role = u64::from(self.role),
            wid = self.wid.0,
            set,
            "role window"
        );
        Ok(())
    }
}

/// The windows of the Spaces that exist among those asked about, front to back.
impl Handler for CopyWindowsWithOptionsAndTags {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        /// Whether a window passes the tests of [`CopyWindowsWithOptionsAndTags`] besides the one for its Space.
        ///
        /// Three rules of Apple's server are missing: the parent of a window with tag bit 7, which decides whether the window is
        /// sticky and can be listed too ([`WindowListOptions::PARENTS`]); the windows at the desktop's levels, which it treats as
        /// sticky in some cases; and [`WindowListOptions::UNDECODED_ORDERED_OUT`].
        fn is_listed(win: &Window, request: &CopyWindowsWithOptionsAndTags) -> bool {
            use WindowListOptions as O;
            let (options, tags) = (request.options, win.tags());
            let tagged = |bit| tags.contains(WindowTags::bit(bit));
            // A connection holds every right on its own windows and none on others, so asking for a right is asking for its own
            // windows, of which connection 0 has none.
            let anyones = request.cid == ConnectionId(0) && !options.intersects(O::RIGHTS);
            let exempt = options.contains(O::TAG_49_OF_ANYONE) && tagged(49);
            if !(anyones || exempt || win.owner() == request.cid) {
                return false;
            }
            if win.level() == WindowLevel::DesktopIcon {
                return options.contains(O::DESKTOP_ICONS);
            }
            let none = WindowTags::default();
            let set = request.set == none
                || if options.contains(O::ALL_SET) {
                    tags.contains(request.set)
                } else {
                    tags.intersects(request.set)
                };
            let clear = request.clear == none
                || if options.contains(O::ANY_CLEAR) {
                    !tags.contains(request.clear)
                } else {
                    !tags.intersects(request.clear)
                };
            if !set || !clear || (tagged(36) && !options.contains(O::TAG_36)) {
                return false;
            }
            if !win.is_ordered_in() {
                return options.contains(O::ORDERED_OUT);
            }
            let sticky = (tagged(11) && !tagged(42)) || tagged(44);
            (!sticky || options.contains(O::STICKY)) && (!tagged(44) || options.contains(O::TAG_44))
        }

        let known: Vec<SpaceId> = self
            .spaces
            .iter()
            .copied()
            .filter(|&space| cx.server.space_type(space).is_some())
            .collect();
        if known.is_empty() && !self.spaces.is_empty() {
            return Err(ReturnCode::CG_ILLEGAL_ARGUMENT);
        }
        let in_spaces = |win: &Window| {
            known.is_empty()
                || cx
                    .server
                    .spaces_for_windows(SpaceMask::ALL, &[win.wid()])
                    .iter()
                    .any(|space| known.contains(space))
        };
        let ids = cx
            .server
            .windows_front_to_back()
            .into_iter()
            .filter(|win| in_spaces(win) && is_listed(win, &self))
            .flat_map(|win| win.wid().0.to_le_bytes())
            .collect();
        Ok(ArrayReply::new(ids))
    }
}

/// Only a Space of the sender's connection is made: no client has asked for any other.
impl Handler for SpaceCreate {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let NewSpace {
            kind,
            identifier,
            pids,
        } = self.new_space();
        let held = cx.server.connection_spaces(cx.client);
        let allowed = self.options.contains(SpaceCreateOptions::CONNECTION)
            && held < MAX_SPACES_PER_CONNECTION
            && identifier.len() <= MAX_PROPERTY_BYTES;
        let space = match kind {
            NewSpaceType::Known(kind) if allowed => cx
                .server
                .create_connection_space(cx.client, kind, identifier),
            _ => None,
        };
        let Some(space) = space else {
            peer_warn!(
                cx.server,
                cx.client,
                "SpaceCreate refused",
                cid = cx.client.0,
                ?kind,
                options = ?self.options,
                held,
                "SpaceCreate refused: over a limit, or a kind of Space this server does not make"
            );
            return Err(ReturnCode::CG_FAILURE);
        };
        tracing::debug!(
            space = space.0,
            ?pids,
            "nothing is done for the processes a Space is for"
        );
        Ok(SpaceCreateReply { space })
    }
}

impl Handler for SpaceDestroy {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if !cx.server.destroy_connection_space(cx.pid, self.space) {
            return Err(ReturnCode::CG_ILLEGAL_ARGUMENT);
        }
        Ok(())
    }
}

impl Handler for ShowSpaces {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.show_spaces(&self.spaces);
        Ok(())
    }
}

impl Handler for AddWindowsToSpaces {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.add_windows_to_spaces(&self.windows, &self.spaces);
        Ok(())
    }
}

/// The one display, which is always the main one.
impl Handler for CopyManagedDisplaySpaces {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let display = cx.server.managed_display();
        let managed = |space: &SpaceRecord| ManagedSpace {
            id: space.id,
            kind: space.kind,
            // The first user Space has none, and nothing asks for a connection's.
            uuid: None,
        };
        let spaces: Vec<_> = display.spaces.iter().map(managed).collect();
        Ok(ArrayReply::new(managed_displays(
            DisplayUuid::MAIN,
            managed(&display.current),
            &spaces,
        )))
    }
}

impl Handler for CopyActiveMenuBarDisplayIdentifier {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(ArrayReply::new(display_identifier(DisplayUuid::MAIN)))
    }
}

/// Apple's server takes preferences that say nothing too.
impl Handler for SetPreferencesForWorkspaces {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if let Some(switch) = self.switches_on_activation() {
            cx.server.session.switch_space_on_activation = Some(switch);
        }
        Ok(())
    }
}

impl Handler for SetNotificationConnectionForWorkspaces {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.session.spaces_listener = Some(self.cid);
        Ok(())
    }
}
