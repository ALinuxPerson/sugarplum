//! How the routines about Spaces are answered, for the log.

use sugarplum_skylight_protocol::spaces::SpaceCall;

use crate::skylight::helpers::Outcome;

pub(in crate::skylight) const fn outcome(call: &SpaceCall) -> Outcome {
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
