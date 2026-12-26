//! What the window routines use to answer.

use std::time::Duration;

use euclid::Transform2D;
use sugarplum_models::{ConnectionId, DesktopPoint, ReturnCode, TransformPlacement, WindowId};
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::window::{
    FoundWindow, GetWindowRightHolder, GetWindowTransform, PropertyValue, WindowCall, WindowRight,
    WindowTransformReply,
};

use crate::skylight::handler::Outcome;
use crate::skylight::helpers::{Answer, reply, words};
use crate::window::WindowAttributes;
use crate::{Backings, HitStart, Outgoing, Window, WindowKey, WindowServer};

/// The `CreateWindow` flags word of the windows that Big Sur answers have an alpha channel (see the `W::Create` handler).
pub(super) const CREATE_FLAGS_WITH_ALPHA: u32 = 0x94;

impl<B: Backings> WindowServer<B> {
    /// The window at a point that input finds, as the two routines answer it.
    pub(super) fn found_window(&self, point: DesktopPoint, start: HitStart) -> Option<FoundWindow> {
        let hit = self.hit_test(point, start)?;
        Some(FoundWindow {
            wid: hit.wid,
            // Nobody owns the menu bar until an app is in front.
            owner: hit.owner.unwrap_or(ConnectionId(0)),
            point: hit.point,
        })
    }

    /// The limit (see [`crate::limits`]) that a request would pass, if any.
    pub(super) fn over_window_limit(
        &self,
        client: ConnectionId,
        key: WindowKey,
        call: &WindowCall,
    ) -> Option<&'static str> {
        use crate::limits::{
            MAX_BLOB_BYTES, MAX_NAMED_REGIONS_PER_WINDOW, MAX_PROPERTIES_PER_CONNECTION,
            MAX_PROPERTIES_PER_WINDOW, MAX_PROPERTY_BYTES,
        };
        use WindowCall as W;
        let region_bytes = |region: &sugarplum_skylight_protocol::formats::region::Region<
            sugarplum_models::WindowLocal,
        >| { region.encode().len() };
        let set = self.window(key).map(|win| &win.attributes);
        match call {
            W::SetProperty(request) => {
                let size = match &request.value {
                    PropertyValue::Other(plist) => plist.len(),
                    PropertyValue::String(text) => text.len(),
                    PropertyValue::Bool(_) | PropertyValue::Real(_) => 8,
                };
                let held = set.map_or(0, |set| set.properties.len());
                let new = set.is_none_or(|set| !set.properties.contains_key(&request.key));
                let on_connection: usize = self
                    .windows
                    .iter()
                    .filter(|win| win.owner() == client)
                    .map(|win| win.attributes.properties.len())
                    .sum();
                if size > MAX_PROPERTY_BYTES {
                    Some("property value bytes")
                } else if new && held >= MAX_PROPERTIES_PER_WINDOW {
                    Some("properties per window")
                } else if new && on_connection >= MAX_PROPERTIES_PER_CONNECTION {
                    Some("properties per connection")
                } else {
                    None
                }
            }
            W::SetRegion(request) => {
                let new = set.is_none_or(|set| !set.regions.contains_key(&request.name));
                let held = set.map_or(0, |set| set.regions.len());
                if region_bytes(&request.region) > MAX_BLOB_BYTES {
                    Some("region bytes")
                } else if new && held >= MAX_NAMED_REGIONS_PER_WINDOW {
                    Some("named regions per window")
                } else {
                    None
                }
            }
            W::Shape(request) => {
                (region_bytes(&request.shape) > MAX_BLOB_BYTES).then_some("shape bytes")
            }
            W::OpaqueShape(request) => {
                (region_bytes(&request.shape) > MAX_BLOB_BYTES).then_some("shape bytes")
            }
            W::EventShape(request) => {
                (region_bytes(&request.shape) > MAX_BLOB_BYTES).then_some("shape bytes")
            }
            W::ShadowProperties(request) => {
                (request.plist.len() > MAX_BLOB_BYTES).then_some("shadow properties bytes")
            }
            W::CornerMask(request) => (request.parameters.len().saturating_add(request.mask.len())
                > MAX_BLOB_BYTES)
                .then_some("corner mask bytes"),
            _ => None,
        }
    }

    /// Store what a client set on a window.
    pub(super) fn set_on_window(
        &mut self,
        key: WindowKey,
        change: impl FnOnce(&mut WindowAttributes),
    ) {
        if let Some(win) = self.windows.get_mut(key) {
            change(&mut win.attributes);
        }
    }

    pub(super) fn change_title(&mut self, key: WindowKey, title: String, fx: &mut Outgoing) {
        self.set_window_title(key, title, fx);
        self.tell_clients(fx);
    }
}

pub(in crate::skylight) const fn outcome(call: &WindowCall) -> Outcome {
    use WindowCall as W;
    match call {
        W::Create(_)
        | W::Shape(_)
        | W::SetLevel(_)
        | W::GetLevel(_)
        | W::Terminate(_)
        | W::Order(_)
        | W::Commit(_)
        | W::Find(_)
        | W::RoutingRecords(_)
        | W::SetTags(_)
        | W::GetTags(_)
        | W::SetResolution(_)
        | W::GetResolution(_)
        | W::SetHasAlpha(_)
        | W::GetHasAlpha(_)
        | W::IsOrderedIn(_)
        | W::DeferredOrdering(_)
        | W::MenuBars(_)
        | W::ShapeBounds(_)
        | W::GetTransform(_)
        | W::SetTransform(_)
        | W::SetAlpha(_)
        | W::SnappingRects(_) => Outcome::Answered,
        W::OpaqueShape(_)
        | W::EventShape(_)
        | W::SetEventMask(_)
        | W::SetOneShot(_)
        | W::SetColorProfile(_)
        | W::GetColorProfile(_)
        | W::EnableOcclusion(_)
        | W::SetProperty(_)
        | W::DeleteProperty(_) => Outcome::Stored,
        W::Constraints(_) => Outcome::Stored,
        W::GetDepth(_)
        | W::MovementGroup(_)
        | W::ManagedDisplay(_)
        | W::Reorder(_)
        | W::BlockOrdering(_)
        | W::MouseFocus(_) => Outcome::Provisional,
        W::OrderingGroup(_)
        | W::AddToOrderingGroup(_)
        | W::RemoveFromOrderingGroup(_)
        | W::Owner(_)
        | W::RightHolder(_)
        | W::OrderFront(_)
        | W::MoveOnSeed(_)
        | W::SetRegion(_)
        | W::DeleteRegion(_) => Outcome::Answered,
        W::ShadowParameters(_)
        | W::ActiveShadow(_)
        | W::KeyAppearance(_)
        | W::MainAppearance(_)
        | W::ShadowProperties(_)
        | W::CornerMask(_)
        | W::TrustedForObscuring(_) => Outcome::Stored,
    }
}

/// The message id of a decoded request, for the status a refusal answers with.
pub(super) fn request_id(call: &WindowCall) -> sugarplum_models::MessageId {
    // The request's header says it; every typed request encodes with its own id.
    sugarplum_skylight_protocol::message::Message::parse(&call.encode())
        .map_or(sugarplum_models::MessageId(0), |message| message.header.id)
}

/// The window a request names, for the requests that [`WindowServer::window_call`] looks one up for.
pub(super) const fn named_window(call: &WindowCall) -> WindowId {
    use WindowCall as W;
    match call {
        W::Create(_)
        | W::Reorder(_)
        | W::MenuBars(_)
        | W::SetTags(_)
        | W::Terminate(_)
        | W::Order(_)
        | W::Commit(_)
        | W::Find(_)
        | W::RoutingRecords(_)
        | W::SnappingRects(_)
        | W::BlockOrdering(_)
        | W::MouseFocus(_) => WindowId::NONE,
        W::TrustedForObscuring(r) => r.wid,
        W::Shape(r) => r.wid,
        W::OpaqueShape(r) => r.wid,
        W::EventShape(r) => r.wid,
        W::ShapeBounds(r) => r.wid,
        W::GetTransform(r) => r.wid,
        W::SetTransform(r) => r.wid,
        W::SetAlpha(r) => r.wid,
        W::SetLevel(r) => r.wid,
        W::GetLevel(r) => r.wid,
        W::GetTags(r) => r.wid,
        W::SetEventMask(r) => r.wid,
        W::SetResolution(r) => r.wid,
        W::GetResolution(r) => r.wid,
        W::SetHasAlpha(r) => r.wid,
        W::GetHasAlpha(r) => r.wid,
        W::GetDepth(r) => r.wid,
        W::IsOrderedIn(r) => r.wid,
        W::SetOneShot(r) => r.wid,
        W::SetColorProfile(r) => r.wid,
        W::GetColorProfile(r) => r.wid,
        W::EnableOcclusion(r) => r.wid,
        W::MovementGroup(r) => r.wid,
        W::OrderingGroup(r) => r.wid,
        W::AddToOrderingGroup(r) => r.wid,
        W::RemoveFromOrderingGroup(r) => r.wid,
        W::SetProperty(r) => r.wid,
        W::DeleteProperty(r) => r.wid,
        W::Owner(r) => r.wid,
        W::RightHolder(r) => r.wid,
        W::ManagedDisplay(r) => r.wid,
        W::MoveOnSeed(r) => r.wid,
        W::ShadowParameters(r) => r.wid,
        W::ActiveShadow(r) => r.wid,
        W::KeyAppearance(r) => r.wid,
        W::MainAppearance(r) => r.wid,
        W::ShadowProperties(r) => r.wid,
        W::CornerMask(r) => r.wid,
        W::SetRegion(r) => r.wid,
        W::DeleteRegion(r) => r.wid,
        W::OrderFront(r) => r.wid,
        W::Constraints(r) => r.wid,
        W::DeferredOrdering(r) => r.wid,
    }
}

/// Whether a request only reads a window. The getters answer for any window of any process, as SkyLight's do; everything
/// else needs the sender to own it.
pub(super) const fn is_getter(call: &WindowCall) -> bool {
    use WindowCall as W;
    matches!(
        call,
        W::ShapeBounds(_)
            | W::GetTransform(_)
            | W::GetLevel(_)
            | W::GetTags(_)
            | W::GetResolution(_)
            | W::GetHasAlpha(_)
            | W::GetDepth(_)
            | W::IsOrderedIn(_)
            | W::GetColorProfile(_)
            | W::MovementGroup(_)
            | W::OrderingGroup(_)
            | W::Owner(_)
            | W::RightHolder(_)
            | W::ManagedDisplay(_)
    )
}

/// The words of a `GetWindowOwner` reply: the owner, the caller's access bits and the window's sharing state. The last two
/// are the recorded constants (docs/reference/windowserver-mig/windows.md, "GetWindowOwner"): no sharing state is kept.
pub(super) const fn owner_words(owner: ConnectionId) -> [u32; 3] {
    [owner.0, 0x1_0000, 1]
}

/// The answer to `GetWindowRightHolder` for a window of `owner`: no right is ever given to another connection here, so the
/// owner has them all.
pub(super) fn right_holder(right: WindowRight, owner: Option<ConnectionId>) -> Answer {
    match owner.filter(|_| right.is_known()) {
        Some(owner) => words::<GetWindowRightHolder, _>([owner.0]),
        None => reply(status_reply(
            GetWindowRightHolder::ID,
            ReturnCode::CG_FAILURE,
        )),
    }
}

/// The answer to `GetWindowTransform` for `win`, or for a window at the desktop's origin that has no transforms. A placement
/// that has none is answered with the identity.
pub(super) fn window_transform(request: GetWindowTransform, win: Option<&Window>) -> Answer {
    let answer = if request.placement == TransformPlacement::MAIN {
        let main = win.map_or_else(Transform2D::identity, Window::main_transform);
        WindowTransformReply::Main(main.cast())
    } else {
        let stored = win.and_then(|win| win.transform(request.placement));
        WindowTransformReply::Stored {
            options: stored.map_or(0, |held| held.options),
            transform: stored.map_or_else(Transform2D::identity, |held| held.transform),
        }
    };
    reply(ReplyMessage::encode(&answer))
}

/// How long a fade of so many seconds lasts, in whole milliseconds. Over a minute is not a fade, and a NaN is no time.
pub(super) fn fade_duration(seconds: f64) -> Duration {
    let millis = (seconds * 1000.0).round().clamp(0.0, 60_000.0);
    Duration::from_millis(millis as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_lasts_whole_milliseconds_up_to_a_minute() {
        for (seconds, millis) in [
            (0.236, 236),
            (0.2364, 236),
            (0.2366, 237),
            (-1.0, 0),
            (f64::NAN, 0),
            (f64::NEG_INFINITY, 0),
            (60.001, 60_000),
            (f64::INFINITY, 60_000),
        ] {
            assert_eq!(
                fade_duration(seconds),
                Duration::from_millis(millis),
                "{seconds}"
            );
        }
    }
}
