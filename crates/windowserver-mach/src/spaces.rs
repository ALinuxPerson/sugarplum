//! Apple's routines about Spaces, answered from the session's Spaces model and its windows.

use euclid::Box2D;
use sugarplum_models::{
    ConnectionId, DisplayUuid, Pid, ReturnCode, SpaceId, SpaceMask, WindowId, WindowLevel,
    WindowTags,
};
use sugarplum_skylight_protocol::connection::{array_reply, bool_reply};
use sugarplum_skylight_protocol::formats::region::Region;
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::session::ArrayReply;
use sugarplum_skylight_protocol::spaces::{
    AddWindowsToSpaces, CopyActiveMenuBarDisplayIdentifier, CopyManagedDisplaySpaces,
    CopyWindowsWithOptionsAndTags, DisplayIdentifier, GetRevealedMenuBarBoundsReply,
    ManagedDisplayCurrentSpaceAllowsWindow, ManagedDisplayGetCurrentSpace,
    ManagedDisplaySetRoleWindow, ManagedSpace, NewSpace, NewSpaceType,
    ReassociateWindowsSpacesByGeometry, SetActiveMenuBarDisplayIdentifier,
    SetNotificationConnectionForWorkspaces, SetPreferencesForWorkspaces, ShowSpaces, SpaceCall,
    SpaceCopyManagedShape, SpaceCopyName, SpaceCreate, SpaceCreateOptions, SpaceCreateReply,
    SpaceDestroy, SpaceGetType, WindowListOptions, current_space_reply, display_identifier,
    managed_displays, space_name_reply, space_type_reply,
};
use sugarplum_skylight_protocol::window::done;
use sugarplum_windowserver_base::{Backings, SpaceRecord, Window};

use crate::MachWindowServer;
use crate::limits::{MAX_PROPERTY_BYTES, MAX_SPACES_PER_CONNECTION};
use crate::request::{Answer, Outcome, reply};

pub(super) const fn outcome(call: &SpaceCall) -> Outcome {
    match call {
        SpaceCall::Name(_)
        | SpaceCall::Type(_)
        | SpaceCall::ManagedShape(_)
        | SpaceCall::Current(_)
        | SpaceCall::Windows(_)
        | SpaceCall::MenuBarBounds(_)
        | SpaceCall::Create(_)
        | SpaceCall::Destroy(_)
        | SpaceCall::ManagedDisplays(_)
        | SpaceCall::MenuBarDisplay(_) => Outcome::Answered,
        SpaceCall::RoleWindow(_)
        | SpaceCall::Show(_)
        | SpaceCall::AddWindows(_)
        | SpaceCall::Preferences(_)
        | SpaceCall::NotificationConnection(_) => Outcome::Stored,
        SpaceCall::AllowsWindow(_)
        | SpaceCall::ActiveMenuBarDisplay(_)
        | SpaceCall::ReassociateWindows(_) => Outcome::Provisional,
    }
}

impl<B: Backings> MachWindowServer<B> {
    pub(super) fn space_call(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        call: &SpaceCall,
    ) -> Answer {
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
            // A window is in the current Space of the only display wherever it is, so there is no other to put it in.
            SpaceCall::ReassociateWindows(request) => {
                tracing::debug!(
                    windows = request.windows.len(),
                    "ReassociateWindowsSpacesByGeometry: nothing to change"
                );
                done::<ReassociateWindowsSpacesByGeometry>()
            }
            SpaceCall::RoleWindow(request) => self.set_role_window(request),
            SpaceCall::Windows(request) => self.windows_of_spaces(request),
            SpaceCall::Create(request) => self.create_space(client, request),
            SpaceCall::Destroy(request) => {
                if self.server.destroy_connection_space(pid, request.space) {
                    done::<SpaceDestroy>()
                } else {
                    status_reply(SpaceDestroy::ID, ReturnCode::CG_ILLEGAL_ARGUMENT)
                }
            }
            SpaceCall::Show(request) => {
                self.server.show_spaces(&request.spaces);
                done::<ShowSpaces>()
            }
            SpaceCall::AddWindows(request) => {
                self.server
                    .add_windows_to_spaces(&request.windows, &request.spaces);
                done::<AddWindowsToSpaces>()
            }
            SpaceCall::ManagedDisplays(_) => self.managed_display_spaces(),
            SpaceCall::MenuBarDisplay(_) => {
                ReplyMessage::encode(&ArrayReply::<CopyActiveMenuBarDisplayIdentifier>::new(
                    display_identifier(DisplayUuid::MAIN),
                ))
            }
            // Apple's server takes preferences that say nothing too.
            SpaceCall::Preferences(request) => {
                if let Some(switch) = request.switches_on_activation() {
                    self.session.switch_space_on_activation = Some(switch);
                }
                done::<SetPreferencesForWorkspaces>()
            }
            SpaceCall::NotificationConnection(request) => {
                self.session.spaces_listener = Some(request.cid);
                done::<SetNotificationConnectionForWorkspaces>()
            }
        })
    }

    /// `SpaceCreate`. Only a Space of the sender's connection is made: no client has asked for any other.
    fn create_space(&mut self, client: ConnectionId, request: &SpaceCreate) -> Vec<u8> {
        let NewSpace {
            kind,
            identifier,
            pids,
        } = request.new_space();
        let held = self.server.connection_spaces(client);
        let allowed = request.options.contains(SpaceCreateOptions::CONNECTION)
            && held < MAX_SPACES_PER_CONNECTION
            && identifier.len() <= MAX_PROPERTY_BYTES;
        let space = match kind {
            NewSpaceType::Known(kind) if allowed => self
                .server
                .create_connection_space(client, kind, identifier),
            _ => None,
        };
        let Some(space) = space else {
            peer_warn!(
                self,
                client,
                "SpaceCreate refused",
                cid = client.0,
                ?kind,
                options = ?request.options,
                held,
                "SpaceCreate refused: over a limit, or a kind of Space this server does not make"
            );
            return status_reply(SpaceCreate::ID, ReturnCode::CG_FAILURE);
        };
        tracing::debug!(
            space = space.0,
            ?pids,
            "nothing is done for the processes a Space is for"
        );
        ReplyMessage::encode(&SpaceCreateReply { space })
    }

    /// `CopyManagedDisplaySpaces`: the one display, which is always the main one.
    fn managed_display_spaces(&self) -> Vec<u8> {
        let display = self.server.managed_display();
        let managed = |space: &SpaceRecord| ManagedSpace {
            id: space.id,
            kind: space.kind,
            // The first user Space has none, and nothing asks for a connection's.
            uuid: None,
        };
        let spaces: Vec<_> = display.spaces.iter().map(managed).collect();
        ReplyMessage::encode(&ArrayReply::<CopyManagedDisplaySpaces>::new(
            managed_displays(DisplayUuid::MAIN, managed(&display.current), &spaces),
        ))
    }

    /// `ManagedDisplaySetRoleWindow`. The status is 0 for a request that changes nothing too, as on Big Sur.
    fn set_role_window(&mut self, request: &ManagedDisplaySetRoleWindow) -> Vec<u8> {
        // An empty text is the display that the window is on, so it names none without a window.
        let display = match &request.display {
            DisplayIdentifier::Other(text) if text.is_empty() => {
                (request.wid != WindowId::NONE).then_some(DisplayUuid::MAIN)
            }
            identifier => identifier.uuid(),
        };
        let set = display.is_some_and(|display| {
            self.server
                .set_role_window(display, request.role, request.wid)
        });
        tracing::debug!(
            display = %request.display,
            role = u64::from(request.role),
            wid = request.wid.0,
            set,
            "role window"
        );
        done::<ManagedDisplaySetRoleWindow>()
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
                    .spaces_for_windows(SpaceMask::ALL, &[win.wid()])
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
