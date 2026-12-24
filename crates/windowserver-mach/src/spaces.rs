//! Apple's routines about Spaces, answered from the session's Spaces model and its windows.

use euclid::Box2D;
use sugarplum_mig::connection::{array_reply, bool_reply};
use sugarplum_mig::message::{MigError, status_reply};
use sugarplum_mig::region::Region;
use sugarplum_mig::routine::{ReplyMessage, RequestMessage};
use sugarplum_mig::spaces::{
    CopyWindowsWithOptionsAndTags, GetRevealedMenuBarBoundsReply,
    ManagedDisplayCurrentSpaceAllowsWindow, ManagedDisplayGetCurrentSpace,
    SetActiveMenuBarDisplayIdentifier, SpaceCall, SpaceCopyManagedShape, SpaceCopyName,
    SpaceGetType, WindowListOptions, current_space_reply, space_name_reply, space_type_reply,
};
use sugarplum_mig::window::done;
use sugarplum_models::{ConnectionId, ReturnCode, SpaceId, SpaceMask, WindowLevel, WindowTags};
use sugarplum_windowserver_base::{Backings, Window};

use super::{Answer, MachWindowServer, Outcome, reply};

pub(super) const fn outcome(call: &SpaceCall) -> Outcome {
    match call {
        SpaceCall::Name(_)
        | SpaceCall::Type(_)
        | SpaceCall::ManagedShape(_)
        | SpaceCall::Current(_)
        | SpaceCall::Windows(_)
        | SpaceCall::MenuBarBounds(_) => Outcome::Answered,
        SpaceCall::AllowsWindow(_) | SpaceCall::ActiveMenuBarDisplay(_) => Outcome::Provisional,
        SpaceCall::RoleWindow(_) => Outcome::Unhandled,
    }
}

impl<B: Backings> MachWindowServer<B> {
    pub(super) fn space_call(&self, call: &SpaceCall) -> Answer {
        reply(match call {
            SpaceCall::Name(request) => self.server.space_name(request.space).map_or_else(
                || status_reply(SpaceCopyName::ID, ReturnCode::CG_INVALID_OPERATION),
                space_name_reply,
            ),
            SpaceCall::Type(request) => self.server.space_type(request.space).map_or_else(
                || status_reply(SpaceGetType::ID, ReturnCode::CG_INVALID_OPERATION),
                space_type_reply,
            ),
            // There is one display, and it shows every Space.
            SpaceCall::ManagedShape(request) => {
                let id = SpaceCopyManagedShape::ID;
                if self.server.space_type(request.space).is_none() {
                    return reply(status_reply(id, ReturnCode::CG_INVALID_OPERATION));
                }
                let display = Box2D::from_size(self.server.desktop().to_i32());
                let region = Region::from_box(display);
                array_reply::<SpaceCopyManagedShape>(region.encode())
            }
            SpaceCall::Current(request) => self.server.current_space(request.display).map_or_else(
                || {
                    let code = ReturnCode::CG_ILLEGAL_ARGUMENT;
                    status_reply(ManagedDisplayGetCurrentSpace::ID, code)
                },
                current_space_reply,
            ),
            SpaceCall::AllowsWindow(request) => self.space_allows_window(*request),
            SpaceCall::MenuBarBounds(request) => {
                let known = self.server.space_type(request.space).is_some();
                ReplyMessage::encode(&GetRevealedMenuBarBoundsReply {
                    bounds: known.then(|| self.server.menu_bar().rect),
                })
            }
            // There is one display, whose menu bar is always the active one.
            SpaceCall::ActiveMenuBarDisplay(request) => {
                tracing::debug!(
                    display = %request.display,
                    time_ns = request.time.as_nanos(),
                    "SetActiveMenuBarDisplayIdentifier: not acted on"
                );
                done::<SetActiveMenuBarDisplayIdentifier>()
            }
            SpaceCall::RoleWindow(_) => return Err(MigError::BadId),
            SpaceCall::Windows(request) => self.windows_of_spaces(request),
        })
    }

    /// `ManagedDisplayCurrentSpaceAllowsWindow`. Provisional for a window with tag bit 42, for which Apple's server has rules
    /// that are not read: a user Space allows every other one.
    fn space_allows_window(&self, request: ManagedDisplayCurrentSpaceAllowsWindow) -> Vec<u8> {
        let id = ManagedDisplayCurrentSpaceAllowsWindow::ID;
        if self.server.find_window(request.wid).is_none() {
            return status_reply(id, ReturnCode::CG_ILLEGAL_ARGUMENT);
        }
        if self.server.current_space(request.display).is_none() {
            return status_reply(id, ReturnCode::CG_FAILURE);
        }
        bool_reply::<ManagedDisplayCurrentSpaceAllowsWindow>(true)
    }

    /// `CopyWindowsWithOptionsAndTags`: the windows of the Spaces that exist among those asked about, front to back.
    fn windows_of_spaces(&self, request: &CopyWindowsWithOptionsAndTags) -> Vec<u8> {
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

        let known: Vec<SpaceId> = request
            .spaces
            .iter()
            .copied()
            .filter(|&space| self.server.space_type(space).is_some())
            .collect();
        if known.is_empty() && !request.spaces.is_empty() {
            return status_reply(
                CopyWindowsWithOptionsAndTags::ID,
                ReturnCode::CG_ILLEGAL_ARGUMENT,
            );
        }
        let in_spaces = |win: &Window| {
            known.is_empty()
                || self
                    .server
                    .spaces_for_windows(SpaceMask::default(), &[win.wid()])
                    .iter()
                    .any(|space| known.contains(space))
        };
        let ids = self
            .server
            .windows_front_to_back()
            .into_iter()
            .filter(|win| in_spaces(win) && is_listed(win, request))
            .flat_map(|win| win.wid().0.to_le_bytes())
            .collect();
        array_reply::<CopyWindowsWithOptionsAndTags>(ids)
    }
}
