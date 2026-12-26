//! What the handlers of several groups use: what an answer is, how it is built, and how it is logged.

use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::request::Call;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::session::StatusReply;
use sugarplum_skylight_protocol::window::{WordsReply, WordsRoutine};

use crate::skylight::{backing, connection, spaces, status_bar, window};

/// A handler's answer: a reply payload, nothing for a routine that has no reply, or the error the error reply
/// carries.
pub(super) type Answer = Result<Option<Vec<u8>>, MigError>;

/// How a routine was answered, for the log line the exploratory run reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display)]
#[display(rename_all = "lowercase")]
pub(super) enum Outcome {
    /// From the server's own state, or by an action on it.
    Answered,
    /// Kept on the connection, to drive events later.
    Stored,
    /// A stand-in: the content is not known yet.
    Provisional,
    /// Not written yet.
    Unhandled,
}

impl Outcome {
    pub(super) const fn of(call: &Call) -> Self {
        match call {
            Call::GetSessionPort(_)
            | Call::GetCoreGraphicsServerVersion(_)
            | Call::NewConnectionPort(_)
            | Call::ConnectionGetPidAndVersion(_)
            | Call::SetFrontProcess(_)
            | Call::GetAppearanceTheme(_)
            | Call::GetSystemUIHasRTLDirection(_)
            | Call::ServerMightHaveAcceleration(_)
            | Call::GetSpaceManagementMode(_)
            | Call::GetDockRectWithReason(_)
            | Call::GetWindowServerTimebase(_)
            | Call::GetDebugOptions(_)
            | Call::GetDisplaySystemState(_)
            | Call::GetMenuBarAutohideEnabled(_)
            | Call::EventAppUnresponsiveStatus(_)
            | Call::InitialEnableOfDisplayUpdates(_) => Self::Answered,
            Call::SetProcessNotifyInterests(_)
            | Call::SetConnectionNotifyInterests(_)
            | Call::SetNotifications(_)
            | Call::SetGestureEventSubmask(_)
            | Call::EnableWindowModificationNotifications(_)
            | Call::EnableOcclusionNotifications(_)
            | Call::CreateApplication(_)
            | Call::SetUniversalOwner(_)
            | Call::SetDockRectWithReason(_)
            | Call::Surface(_) => Self::Stored,
            Call::GetEventShmem(_)
            | Call::GetDisplayShmem(_)
            | Call::GetRealtimeDisplayInfoShmem(_)
            | Call::SessionDeathWatchPort(_)
            | Call::GetDevices(_) => Self::Provisional,
            Call::Window(call) => window::helpers::outcome(call),
            Call::Connection(call) => connection::helpers::outcome(call),
            Call::Spaces(call) => spaces::helpers::outcome(call),
            Call::Backing(call) => backing::helpers::outcome(call),
            Call::PostBroadcastNotification(_) => Self::Answered,
            Call::StatusBar(call) => status_bar::helpers::outcome(call),
            Call::Unhandled(_) => Self::Unhandled,
        }
    }
}

/// The answer that carries a reply.
pub(super) const fn reply(bytes: Vec<u8>) -> Answer {
    Ok(Some(bytes))
}

/// The answer of a routine whose reply is a success status and `N` words.
pub(super) fn words<R: WordsRoutine, const N: usize>(words: [u32; N]) -> Answer {
    reply(ReplyMessage::encode(&WordsReply::<R, N>::new(words)))
}

/// The reply of a routine that returns only a status, success.
pub(super) fn done<R: RequestMessage>() -> Answer {
    Ok(Some(ReplyMessage::encode(&StatusReply::<R>::success())))
}
