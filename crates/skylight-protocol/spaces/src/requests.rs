//! The requests about Spaces and managed displays, and the enum that decodes them.

mod impls;

use sugarplum_models::{
    ConnectionId, DisplayUuid, SpaceId, SpaceMask, WindowId, WindowRole, WindowTags,
};
use sugarplum_skylight_protocol_base::body::{LossyText, MAX_NAME, OutOfLine, OutOfLineList};
use sugarplum_skylight_protocol_base::fields::DisplayIdentifier;
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::{calls, request};

use super::{SpaceCreateOptions, WindowListOptions};
use crate::replies::{
    GetSpaceManagementModeReply, ManagedDisplayGetCurrentSpaceReply, SpaceCopyNameReply,
    SpaceCreateReply, SpaceGetTypeReply,
};

calls! {
    /// A decoded routine about Spaces.
    SpaceCall -> SpaceReply {
        Name(SpaceCopyName),
        Type(SpaceGetType),
        ManagedShape(SpaceCopyManagedShape),
        Current(ManagedDisplayGetCurrentSpace),
        AllowsWindow(ManagedDisplayCurrentSpaceAllowsWindow),
        RoleWindow(ManagedDisplaySetRoleWindow),
        Windows(CopyWindowsWithOptionsAndTags),
        Create(SpaceCreate),
        Destroy(SpaceDestroy),
        Show(ShowSpaces),
        AddWindows(AddWindowsToSpaces),
        ManagedDisplays(CopyManagedDisplaySpaces),
        Preferences(SetPreferencesForWorkspaces),
        ReassociateWindows(ReassociateWindowsSpacesByGeometry),
        NotificationConnection(SetNotificationConnectionForWorkspaces),
        Spaces(CopySpaces),
        SpacesForWindows(CopySpacesForWindows),
        EnsureSpace(EnsureSpaceSwitchToActiveProcess),
        ManagementMode(GetSpaceManagementMode),
    }
}

request! {
    /// `SpaceCopyName` (29533): a Space's name.
    ///
    /// - **Reply:** [`SpaceCopyNameReply`](super::SpaceCopyNameReply), or status 1010 for a Space that does not exist.
    /// - **Samples:** 22.
    #[derive(Copy, Eq)]
    SpaceCopyName = 29533 -> SpaceCopyNameReply {
        /// The Space: 1 in every sample.
        space: SpaceId,
    }
}

request! {
    /// `SpaceGetType` (29535): a Space's type.
    ///
    /// - **Reply:** [`SpaceGetTypeReply`](super::SpaceGetTypeReply), or status 1010 for a Space that does not exist.
    /// - **Samples:** 33.
    #[derive(Copy, Eq)]
    SpaceGetType = 29535 -> SpaceGetTypeReply {
        /// The Space.
        space: SpaceId,
    }
}

request! {
    /// `ManagedDisplayGetCurrentSpace` (29558): the Space a display shows.
    ///
    /// - **Reply:** [`ManagedDisplayGetCurrentSpaceReply`](super::ManagedDisplayGetCurrentSpaceReply), or status 1001 for a display that does not
    ///   exist.
    /// - **Samples:** 15.
    #[derive(Copy, Eq)]
    ManagedDisplayGetCurrentSpace = 29558 -> ManagedDisplayGetCurrentSpaceReply {
        /// The display: [`DisplayUuid::MAIN`] in every sample.
        display: DisplayUuid,
    }
}

request! {
    /// `ManagedDisplayCurrentSpaceAllowsWindow` (29573): whether a window can be shown in the Space a display shows.
    ///
    /// - **Reply:** a boolean, or status 1001 for a window that
    ///   does not exist and 1000 for a display that does not.
    /// - **Samples:** 4, and the reply is true in all.
    #[derive(Copy, Eq)]
    ManagedDisplayCurrentSpaceAllowsWindow = 29573 -> bool {
        /// The display: [`DisplayUuid::MAIN`] in every sample.
        display: DisplayUuid,
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `SpaceCopyManagedShape` (29562): the part of the desktop a Space is shown on.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a serialized
    ///   [`Region`](sugarplum_skylight_protocol_base::formats::region::Region), whose count is its length in bytes, or
    ///   status 1010 for a Space that does not exist.
    /// - **Samples:** 4. The region is all of the one display in all.
    #[derive(Copy, Eq)]
    SpaceCopyManagedShape = 29562 -> ArrayReply<Self> {
        /// The Space: 1 in every sample.
        space: SpaceId,
    }
}

request! {
    /// `ManagedDisplaySetRoleWindow` (29577): name the window that has a role on a display.
    ///
    /// - **Reply:** none. The status is 0 whatever the server makes of it.
    /// - **Samples:** none; the layout is from the client and the stub.
    ///
    /// Finder names its desktop window.
    #[derive(Eq)]
    ManagedDisplaySetRoleWindow = 29577 -> () {
        /// The display, or an empty text for the one the window is on.
        display: DisplayIdentifier as LossyText<MAX_NAME>,
        /// The role.
        role: WindowRole,
        /// The window, or 0 for none.
        wid: WindowId,
    }
}

request! {
    /// `CopyWindowsWithOptionsAndTags` (29526): the windows of Spaces, front to back.
    ///
    /// - **Request:** complex, one out-of-line array of `u64` Space ids whose number is in the body, with what is left
    ///   of a size that is not a multiple of eight ignored.
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of `u32` window ids, whose count
    ///   is the number of ids, or status 1001 if there are Space ids and none of them exists.
    /// - **Samples:** 50.
    #[derive(Eq)]
    CopyWindowsWithOptionsAndTags = 29526 -> ArrayReply<Self> {
        /// The connection whose windows to list, or 0 for everyone's.
        cid: ConnectionId,
        /// The Spaces, or none for every Space.
        spaces: Vec<SpaceId> as OutOfLineList,
        /// Which windows to list.
        options: WindowListOptions,
        /// Tags a listed window has any one of ([`WindowListOptions::ALL_SET`]: all of), or none for any window.
        set: WindowTags,
        /// Tags a listed window has none of ([`WindowListOptions::ANY_CLEAR`]: not all of), or none for any window.
        clear: WindowTags,
    }
}

request! {
    /// `SpaceCreate` (29528): make a Space, which is not shown and has no windows.
    ///
    /// - **Reply:** [`SpaceCreateReply`](super::SpaceCreateReply), or status 1000.
    /// - **Samples:** 4, and 7 in `goal27-mig-dock`.
    #[derive(Eq)]
    SpaceCreate = 29528 -> SpaceCreateReply {
        /// Whose it is: [the connection's](SpaceCreateOptions::CONNECTION) in every sample.
        options: SpaceCreateOptions,
        /// What it is, a dictionary: see [`Self::new_space`].
        attributes: Plist as OutOfLine,
    }
}

request! {
    /// `SpaceDestroy` (29529): destroy a Space.
    ///
    /// - **Reply:** none. The status is 1001 for a Space that does not exist, and 0 for one of another process, which
    ///   stays.
    /// - **Samples:** 1 in `goal27-mig-dock`.
    #[derive(Copy, Eq)]
    SpaceDestroy = 29529 -> () {
        /// The Space.
        space: SpaceId,
    }
}

request! {
    /// `ShowSpaces` (29522): show Spaces over the current one.
    ///
    /// - **Reply:** none. The status is 0, also for a Space that does not exist, which is passed over.
    /// - **Samples:** 8, and 7 in `goal27-mig-dock`.
    #[derive(Eq)]
    ShowSpaces = 29522 -> () {
        /// The Spaces, one in every sample.
        spaces: Vec<SpaceId> as OutOfLineList,
    }
}

request! {
    /// `AddWindowsToSpaces` (29519): put every window in every Space, beside those it is in.
    ///
    /// - **Reply:** none. The status is 0, also for a Space that does not exist.
    /// - **Samples:** 4, and 9 in `goal27-mig-dock`.
    #[derive(Eq)]
    AddWindowsToSpaces = 29519 -> () {
        /// The windows, one in every sample.
        windows: Vec<WindowId> as OutOfLineList,
        /// The Spaces, one in every sample.
        spaces: Vec<SpaceId> as OutOfLineList,
    }
}

request! {
    /// `ReassociateWindowsSpacesByGeometry` (29575): put windows in the Spaces of the display they are on now.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 12, 3 in `goal27-mig-status-items`, 2 in `goal27-mig-dock` and 1 in `goal27-mig-menu3`.
    ///
    /// The meaning is from the name.
    #[derive(Eq)]
    ReassociateWindowsSpacesByGeometry = 29575 -> () {
        /// The windows, one in every sample.
        windows: Vec<WindowId> as OutOfLineList,
    }
}

request! {
    /// `CopyManagedDisplaySpaces` (29556): the displays with the Spaces that can be switched to on each.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a property list
    ///   ([`managed_displays`](super::managed_displays)), whose count is its length in bytes.
    /// - **Samples:** 3 in `goal27-mig-dock`.
    CopyManagedDisplaySpaces = 29556 -> ArrayReply<Self>
}

request! {
    /// `SetPreferencesForWorkspaces` (29456): the user's settings for Spaces.
    ///
    /// - **Reply:** a status, 0.
    /// - **Samples:** 2 in `goal27-mig-dock`.
    #[derive(Eq)]
    SetPreferencesForWorkspaces = 29456 -> () {
        /// The settings, a dictionary: see [`Self::switches_on_activation`].
        preferences: Plist as OutOfLine,
    }
}

request! {
    /// `SetNotificationConnectionForWorkspaces` (29440): which connection hears of changes to Spaces.
    ///
    /// - **Reply:** a status, 0.
    /// - **Samples:** 2 in `goal27-mig-dock`.
    ///
    /// What the connection is sent is not known.
    #[derive(Copy, Eq)]
    SetNotificationConnectionForWorkspaces = 29440 -> () {
        /// The connection: the sender's own in both samples.
        cid: ConnectionId,
    }
}

request! {
    /// `EnsureSpaceSwitchToActiveProcess` (29650): not understood beyond the name.
    ///
    /// - **Request:** 24 bytes, no arguments.
    /// - **Reply:** none.
    /// - **Samples:** 8.
    EnsureSpaceSwitchToActiveProcess = 29650 -> ()
}

request! {
    /// `CopySpaces` (29524): the Space ids a mask selects.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of `u64` ids, whose count is the
    ///   number of ids.
    /// - **Samples:** 50, all with the mask `0x80007`. The reply is the one Space `1` on the reference VM.
    #[derive(Copy)]
    CopySpaces = 29524 -> ArrayReply<Self> {
        /// Which Spaces to report.
        mask: SpaceMask,
    }
}

request! {
    /// `CopySpacesForWindows` (29525): the Spaces that hold windows.
    ///
    /// - **Request:** complex, one out-of-line array of `u32` window ids: a mask and the number of windows, which must
    ///   equal the array's size over four, rounded down, else `MIG_TYPE_ERROR`.
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of `u64` Space ids, whose count is
    ///   the number of ids.
    /// - **Samples:** 42, each of one window, with the masks `0x10007` and `0x40007`.
    #[derive(Eq)]
    CopySpacesForWindows = 29525 -> ArrayReply<Self> {
        /// Which Spaces to report.
        mask: SpaceMask,
        /// The windows.
        windows: Vec<WindowId> as OutOfLineList,
    }
}

request! {
    /// `GetSpaceManagementMode` (29555): whether Spaces are managed per display.
    ///
    /// - **Client:** `SLSGetSpaceManagementMode`.
    /// - **Reply:** [`GetSpaceManagementModeReply`](super::GetSpaceManagementModeReply).
    /// - **Samples:** 35.
    GetSpaceManagementMode = 29555 -> GetSpaceManagementModeReply
}
