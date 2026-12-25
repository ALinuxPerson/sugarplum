//! The requests about Spaces and managed displays, and the enum that decodes them.

mod impls;

use sugarplum_models::{
    ConnectionId, DisplayUuid, HostTime, SpaceId, WindowId, WindowRole, WindowTags,
};

use super::{DisplayIdentifier, SpaceCreateOptions, WindowListOptions};
use crate::body::{LossyText, MAX_NAME, OutOfLine, OutOfLineList};
use crate::formats::plist::Plist;
use crate::macros::{calls, request};

calls! {
    /// A decoded routine about Spaces.
    SpaceCall {
        Name(SpaceCopyName),
        Type(SpaceGetType),
        ManagedShape(SpaceCopyManagedShape),
        Current(ManagedDisplayGetCurrentSpace),
        AllowsWindow(ManagedDisplayCurrentSpaceAllowsWindow),
        MenuBarBounds(GetRevealedMenuBarBounds),
        ActiveMenuBarDisplay(SetActiveMenuBarDisplayIdentifier),
        RoleWindow(ManagedDisplaySetRoleWindow),
        Windows(CopyWindowsWithOptionsAndTags),
        Create(SpaceCreate),
        Destroy(SpaceDestroy),
        Show(ShowSpaces),
        AddWindows(AddWindowsToSpaces),
        ManagedDisplays(CopyManagedDisplaySpaces),
        MenuBarDisplay(CopyActiveMenuBarDisplayIdentifier),
        Preferences(SetPreferencesForWorkspaces),
        NotificationConnection(SetNotificationConnectionForWorkspaces),
    }
}

request! {
    /// `SpaceCopyName` (29533, 22 samples): a Space's name. Reply: [`space_name_reply`](super::space_name_reply), or status 1010 for a Space that does
    /// not exist.
    #[derive(Copy, Eq)]
    SpaceCopyName = 29533 {
        /// The Space: 1 in every sample.
        space: SpaceId,
    }
}

request! {
    /// `SpaceGetType` (29535, 33 samples): a Space's type. Reply: [`space_type_reply`](super::space_type_reply), or status 1010 for a Space that does
    /// not exist.
    #[derive(Copy, Eq)]
    SpaceGetType = 29535 {
        /// The Space.
        space: SpaceId,
    }
}

request! {
    /// `ManagedDisplayGetCurrentSpace` (29558, 15 samples): the Space a display shows. Reply: [`current_space_reply`](super::current_space_reply), or
    /// status 1001 for a display that does not exist.
    #[derive(Copy, Eq)]
    ManagedDisplayGetCurrentSpace = 29558 {
        /// The display: [`DisplayUuid::MAIN`] in every sample.
        display: DisplayUuid,
    }
}

request! {
    /// `ManagedDisplayCurrentSpaceAllowsWindow` (29573, 4 samples): whether a window can be shown in the Space a display shows.
    /// Reply: [`BoolReply`](crate::window::BoolReply), 1 in every sample, or status 1001 for a window that does not exist and
    /// 1000 for a display that does not.
    #[derive(Copy, Eq)]
    ManagedDisplayCurrentSpaceAllowsWindow = 29573 {
        /// The display: [`DisplayUuid::MAIN`] in every sample.
        display: DisplayUuid,
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `GetRevealedMenuBarBounds` (29568, 3 samples): where the menu bar of a Space is when it is shown. Reply:
    /// [`GetRevealedMenuBarBoundsReply`](super::GetRevealedMenuBarBoundsReply).
    #[derive(Copy, Eq)]
    GetRevealedMenuBarBounds = 29568 {
        /// The Space.
        space: SpaceId,
    }
}

request! {
    /// `SpaceCopyManagedShape` (29562, 4 samples): the part of the desktop a Space is shown on. Reply:
    /// [`ArrayReply`](crate::session::ArrayReply) of a serialized [`Region`](crate::formats::region::Region), all of
    /// the one display in every sample, whose count is its length in bytes, or status 1010 for a Space that does not exist.
    #[derive(Copy, Eq)]
    SpaceCopyManagedShape = 29562 {
        /// The Space: 1 in every sample.
        space: SpaceId,
    }
}

request! {
    /// `SetActiveMenuBarDisplayIdentifier` (29567, 3 samples, 88 bytes, no reply port): make the display with the menu the
    /// user opened the active one, whose bar is not dimmed. The identifier is an inline string.
    #[derive(Eq)]
    SetActiveMenuBarDisplayIdentifier = 29567 {
        /// The display: [`DisplayUuid::MAIN`] in every sample.
        display: DisplayIdentifier as LossyText<MAX_NAME>,
        /// When it became active. The server ignores a request older than the last one it took.
        time: HostTime,
    }
}

request! {
    /// `ManagedDisplaySetRoleWindow` (29577, no recording; the layout is from the client and the stub; no reply port): name the
    /// window that has a role on a display. Finder names its desktop window. The status is 0 whatever the server makes of it.
    #[derive(Eq)]
    ManagedDisplaySetRoleWindow = 29577 {
        /// The display, or an empty text for the one the window is on.
        display: DisplayIdentifier as LossyText<MAX_NAME>,
        /// The role.
        role: WindowRole,
        /// The window, or 0 for none.
        wid: WindowId,
    }
}

request! {
    /// `CopyWindowsWithOptionsAndTags` (29526, 50 samples): the windows of Spaces, front to back. Complex, one out-of-line
    /// array of `u64` Space ids whose number is in the body, with what is left of a size that is not a multiple of eight
    /// ignored. Reply: [`ArrayReply`](crate::session::ArrayReply) of `u32` window ids, whose count is the number of ids, or
    /// status 1001 if there are Space ids and none of them exists.
    #[derive(Eq)]
    CopyWindowsWithOptionsAndTags = 29526 {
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
    /// `SpaceCreate` (29528, 4 samples and 7 in `goal27-mig-dock`): make a Space, which is not shown and has no windows.
    /// Reply: [`SpaceCreateReply`](super::SpaceCreateReply), or status 1000.
    #[derive(Eq)]
    SpaceCreate = 29528 {
        /// Whose it is: [the connection's](SpaceCreateOptions::CONNECTION) in every sample.
        options: SpaceCreateOptions,
        /// What it is, a dictionary: see [`Self::new_space`].
        attributes: Plist as OutOfLine,
    }
}

request! {
    /// `SpaceDestroy` (29529, 1 sample in `goal27-mig-dock`, no reply port): destroy a Space. The status is 1001 for a Space
    /// that does not exist, and 0 for one of another process, which stays.
    #[derive(Copy, Eq)]
    SpaceDestroy = 29529 {
        /// The Space.
        space: SpaceId,
    }
}

request! {
    /// `ShowSpaces` (29522, 8 samples and 7 in `goal27-mig-dock`, no reply port): show Spaces over the current one. The
    /// status is 0, also for a Space that does not exist, which is passed over.
    #[derive(Eq)]
    ShowSpaces = 29522 {
        /// The Spaces, one in every sample.
        spaces: Vec<SpaceId> as OutOfLineList,
    }
}

request! {
    /// `AddWindowsToSpaces` (29519, 4 samples and 9 in `goal27-mig-dock`, no reply port): put every window in every Space,
    /// beside those it is in. The status is 0, also for a Space that does not exist.
    #[derive(Eq)]
    AddWindowsToSpaces = 29519 {
        /// The windows, one in every sample.
        windows: Vec<WindowId> as OutOfLineList,
        /// The Spaces, one in every sample.
        spaces: Vec<SpaceId> as OutOfLineList,
    }
}

request! {
    /// `CopyManagedDisplaySpaces` (29556, 3 samples in `goal27-mig-dock`): the displays with the Spaces that can be switched
    /// to on each. Reply: [`ArrayReply`](crate::session::ArrayReply) of a property list
    /// ([`managed_displays`](super::managed_displays)), whose count is its length in bytes.
    CopyManagedDisplaySpaces = 29556
}

request! {
    /// `CopyActiveMenuBarDisplayIdentifier` (29566, 1 sample in `goal27-mig-dock`): the display whose menu bar is the active
    /// one. Reply: [`ArrayReply`](crate::session::ArrayReply) of a property list that is its UUID as a string
    /// ([`display_identifier`](super::display_identifier)), whose count is its length in bytes.
    CopyActiveMenuBarDisplayIdentifier = 29566
}

request! {
    /// `SetPreferencesForWorkspaces` (29456, 2 samples in `goal27-mig-dock`): the user's settings for Spaces. Reply: a
    /// status, 0.
    #[derive(Eq)]
    SetPreferencesForWorkspaces = 29456 {
        /// The settings, a dictionary: see [`Self::switches_on_activation`].
        preferences: Plist as OutOfLine,
    }
}

request! {
    /// `SetNotificationConnectionForWorkspaces` (29440, 2 samples in `goal27-mig-dock`): which connection hears of changes
    /// to Spaces. What it is sent is not known. Reply: a status, 0.
    #[derive(Copy, Eq)]
    SetNotificationConnectionForWorkspaces = 29440 {
        /// The connection: the sender's own in both samples.
        cid: ConnectionId,
    }
}
