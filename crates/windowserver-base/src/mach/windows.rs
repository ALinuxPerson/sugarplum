//! Apple's window routines, answered by the same functions the socket protocol's window messages use.
//!
//! Each handler builds the [`ClientMessage`] the Rust SkyLight overlay would have sent for the same SkyLight call and
//! applies it with [`WindowServer::apply`], or reads the window's state; so a window made over Mach is the same window
//! as one made over the socket, and the existing tests of `apply` cover both. What the socket protocol has no state
//! for is stored on the window ([`MachWindow`](crate::window::MachWindow)) so a getter returns what was set.

use sugarplum_mig::message::MigError;
use sugarplum_mig::message::status_reply;
use sugarplum_mig::routine::{ReplyMessage, RequestMessage};
use sugarplum_mig::window::{
    BoolReply, CreateWindowReply, MovementGroupReply, PropertyValue, ResolutionReply,
    ShapeBoundsReply, WINDOW_STATE_PAGE_SIZE, WindowCall, WordsReply, done,
};
use sugarplum_models::{
    ConnectionId, Desktop, DesktopPoint, DesktopRect, MemoryAccess, Pid, PixelScale, ReturnCode,
    Seq, WindowId, WindowTags,
};
use sugarplum_protocol::{ClientMessage, FadeProperty};

use super::{Answer, Outcome};
use crate::window::DEFAULT_COLOR_SPACE;
use crate::{Backings, Effects, Window, WindowServer};

pub(super) const fn outcome(call: &WindowCall) -> Outcome {
    use WindowCall as W;
    match call {
        W::Create(_)
        | W::Shape(_)
        | W::SetLevel(_)
        | W::GetLevel(_)
        | W::SetTags(_)
        | W::GetTags(_)
        | W::SetResolution(_)
        | W::GetResolution(_)
        | W::SetHasAlpha(_)
        | W::GetHasAlpha(_)
        | W::IsOrderedIn(_)
        | W::DeferredOrdering(_)
        | W::ShapeBounds(_) => Outcome::Answered,
        W::OpaqueShape(_)
        | W::EventShape(_)
        | W::SetEventMask(_)
        | W::SetOneShot(_)
        | W::SetColorProfile(_)
        | W::GetColorProfile(_)
        | W::EnableOcclusion(_)
        | W::SetProperty(_)
        | W::DeleteProperty(_) => Outcome::Stored,
        W::MenuBars(_) => Outcome::Acknowledged,
        W::Constraints(_) => Outcome::Stored,
        W::GetDepth(_) | W::MovementGroup(_) | W::ManagedDisplay(_) | W::Reorder(_) => {
            Outcome::Provisional
        }
        W::Owner(_)
        | W::OrderFront(_)
        | W::MoveOnSeed(_)
        | W::SetRegion(_)
        | W::DeleteRegion(_) => Outcome::Answered,
        W::ShadowParameters(_)
        | W::ActiveShadow(_)
        | W::KeyAppearance(_)
        | W::MainAppearance(_)
        | W::ShadowProperties(_)
        | W::CornerMask(_) => Outcome::Stored,
    }
}

/// The `CreateWindow` flags word of the windows that Big Sur answers have an alpha channel (see the `W::Create` handler).
const CREATE_FLAGS_WITH_ALPHA: u32 = 0x94;

/// A word of the tag bits a request carries as a 64-bit value.
fn tags_of(low: u32, high: u32) -> WindowTags {
    WindowTags::from_prefix(&(u64::from(low) | (u64::from(high) << 32)).to_le_bytes())
}

impl<B: Backings> WindowServer<B> {
    pub(super) fn window_call(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        call: WindowCall,
        fx: &mut Effects,
    ) -> Answer {
        use WindowCall as W;
        let reply = |bytes: Vec<u8>| Ok(Some(bytes));
        let id = request_id(&call);
        if let W::DeferredOrdering(request) = &call {
            // Apple's server brings the window to the front if `force` is set or the event number is newer than the last one
            // it handled, then activates the process if `activate` is set (docs/internals/windowserver-mig.md, "Smaller
            // routines"). Ours completes the pending click only, as the socket path does, and does not act on the two flags.
            tracing::debug!(
                pid = pid.0,
                wid = request.wid.0,
                psn = %request.psn,
                force = request.force,
                activate = request.activate,
                event_time = request.event_time,
                event_number = request.event_number,
                activation_number = request.activation_number,
                "deferred ordering over Mach"
            );
        }
        // The status of a request that names no window of this server: nothing changes.
        let failure = status_reply(id, ReturnCode::CG_FAILURE);
        // A list of windows (`SetWindowListTags`): each one the sender owns is changed; if it owns none the request fails
        // as an unknown window does.
        if let W::SetTags(request) = &call {
            let owned: Vec<WindowId> = request
                .windows
                .iter()
                .copied()
                .filter(|&wid| self.owns_window(client, pid, wid))
                .collect();
            if owned.is_empty() {
                return reply(failure);
            }
            for wid in owned {
                let mask = tags_of(request.tags_low, request.tags_high);
                let changed = self.apply(
                    pid,
                    Seq::default(),
                    ClientMessage::WindowTags {
                        wid,
                        mask,
                        clear: request.clear,
                    },
                    fx,
                );
                fx.redraw |= changed;
            }
            return reply(done::<sugarplum_mig::window::SetWindowListTags>());
        }
        // Every routine but these three names a window.
        let window = match &call {
            W::Create(_) | W::Reorder(_) | W::MenuBars(_) | W::SetTags(_) => WindowId::NONE,
            W::Shape(r) => r.wid,
            W::OpaqueShape(r) => r.wid,
            W::EventShape(r) => r.wid,
            W::ShapeBounds(r) => r.wid,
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
            W::SetProperty(r) => r.wid,
            W::DeleteProperty(r) => r.wid,
            W::Owner(r) => r.wid,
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
        };
        let names_a_window = !matches!(call, W::Create(_) | W::Reorder(_) | W::MenuBars(_));
        // The getters answer for any window of any process, as SkyLight's do; everything else needs the sender to own it.
        let getter = matches!(
            call,
            W::ShapeBounds(_)
                | W::GetLevel(_)
                | W::GetTags(_)
                | W::GetResolution(_)
                | W::GetHasAlpha(_)
                | W::GetDepth(_)
                | W::IsOrderedIn(_)
                | W::GetColorProfile(_)
                | W::MovementGroup(_)
                | W::Owner(_)
                | W::ManagedDisplay(_)
        );
        // A window that does not exist, window 0 included, is answered with 1000 and nothing changes.
        let existing = self.windows.find(window).map(|win| win.key());
        if names_a_window && existing.is_none() {
            tracing::debug!(
                pid = pid.0,
                wid = window.0,
                id = id.0,
                "Mach window request for no window"
            );
            return reply(failure);
        }
        // A getter on another process's window reads it by its number, whoever owns it.
        let key = if getter {
            existing.unwrap_or((pid, window))
        } else {
            (pid, window)
        };
        if names_a_window && !getter && !self.owns_window(client, pid, window) {
            tracing::debug!(
                pid = pid.0,
                wid = window.0,
                "Mach window request for a window the sender does not own"
            );
            return Err(MigError::BadArguments);
        }
        if let Some(limit) = self.over_window_limit(client, key, &call) {
            peer_warn!(
                self,
                client,
                "window limit",
                cid = client.0,
                pid = pid.0,
                wid = window.0,
                limit,
                "window request refused: over a limit"
            );
            return reply(failure);
        }
        let apply = |server: &mut Self, message: ClientMessage, fx: &mut Effects| {
            let changed = server.apply(pid, Seq::default(), message, fx);
            fx.redraw |= changed;
        };
        match call {
            W::Create(request) => {
                // The initial shape's unit is not established by the recordings (empty, 1x1 or 1280x24, at 0 0); like the overlay's
                // `SLSNewWindow`, which takes the bounds of its region as the frame, it is read as desktop points.
                let rect = request
                    .shape
                    .cast_unit::<Desktop>()
                    .bounds()
                    .map_or_else(DesktopRect::default, DesktopRect::from_box);
                let Some((wid, changed)) =
                    self.create_window(client, pid, rect, request.backing, fx)
                else {
                    return reply(sugarplum_mig::message::status_reply(
                        sugarplum_mig::window::CreateWindow::ID,
                        ReturnCode::CG_FAILURE,
                    ));
                };
                fx.redraw |= changed;
                // Not ordered in until the app orders it: a frame that arrives first is stored, not mapped.
                if let Some(win) = self.windows.get_mut((pid, wid)) {
                    win.ordered = Some(false);
                }
                // Whether a new window has an alpha channel depends on `CreateWindow`'s flags word. The four recordings hold 80
                // windows: 40 made with 0x94 (has alpha, every one), 8 with 0x20d (no alpha, every one; each app then calls
                // `SetWindowHasAlpha(1)`), and 32 with 0, whose has-alpha nobody asked. No rule over the bits follows from
                // two values, so exactly these two are modelled and any other word keeps the default (no alpha).
                if request.flags == CREATE_FLAGS_WITH_ALPHA {
                    apply(
                        self,
                        ClientMessage::WindowOpacity { wid, opaque: false },
                        fx,
                    );
                }
                if request.tags != 0 {
                    let tags = tags_of(request.tags as u32, (request.tags >> 32) as u32);
                    apply(
                        self,
                        ClientMessage::WindowTags {
                            wid,
                            mask: tags,
                            clear: false,
                        },
                        fx,
                    );
                }
                // The window's state page stays read-write: nothing known says the client only reads it (unlike the
                // event and display pages), so it keeps the access the relay always gave.
                let Some(state) = self.new_memory(
                    client,
                    WINDOW_STATE_PAGE_SIZE,
                    &[],
                    MemoryAccess::ReadWrite,
                    fx,
                ) else {
                    return Err(MigError::BadArguments);
                };
                reply(ReplyMessage::encode(&CreateWindowReply {
                    state,
                    wid,
                    connection: client,
                    unknown: 0x3_0007,
                    one: 1,
                    color_space: DEFAULT_COLOR_SPACE,
                }))
            }
            // The region is in window coordinates (every recorded Calculator region starts at 0 0): a shape sets the size and
            // keeps the origin, which `MoveWindowOnMatchingDisplayChangedSeed` sets.
            W::Shape(request) => {
                // The frame the shape would have at the window's current origin: window-local points to desktop points.
                let origin = self
                    .windows
                    .get(key)
                    .map_or_else(DesktopPoint::default, |win| win.rect.origin);
                // A corner that does not fit in desktop points is refused as bad arguments, changing nothing.
                let rect = match request.shape.bounds() {
                    None => DesktopRect::default(),
                    Some(bounds) => DesktopRect::from_window_box(bounds, origin)
                        .ok_or(MigError::BadArguments)?,
                };
                apply(
                    self,
                    ClientMessage::Shape {
                        wid: request.wid,
                        rect,
                        keep_origin: true,
                    },
                    fx,
                );
                reply(done::<sugarplum_mig::window::ShapeWindow>())
            }
            W::OpaqueShape(request) => {
                self.mach_window(key, |mach| mach.opaque_shape = request.shape);
                reply(done::<sugarplum_mig::window::SetWindowOpaqueShape>())
            }
            W::EventShape(request) => {
                self.mach_window(key, |mach| mach.event_shape = request.shape);
                reply(done::<sugarplum_mig::window::SetWindowEventShape>())
            }
            W::ShapeBounds(_) => {
                let rect = self
                    .windows
                    .get(key)
                    .map(|win| win.rect)
                    .unwrap_or_default();
                reply(ReplyMessage::encode(&ShapeBoundsReply { rect }))
            }
            W::SetLevel(request) => {
                apply(
                    self,
                    ClientMessage::Level {
                        wid: request.wid,
                        level: request.level,
                    },
                    fx,
                );
                reply(done::<sugarplum_mig::window::SetWindowLevel>())
            }
            W::GetLevel(_) => {
                let level = self.windows.get(key).map_or(0, |win| i32::from(win.level));
                reply(ReplyMessage::encode(&WordsReply::<
                    sugarplum_mig::window::GetWindowLevel,
                    1,
                >::new([
                    level.cast_unsigned()
                ])))
            }
            W::SetTags(_) => unreachable!("handled above"),
            W::GetTags(_) => {
                let tags = self.windows.get(key).map_or(0, |win| win.tags.as_u128());
                reply(ReplyMessage::encode(&WordsReply::<
                    sugarplum_mig::window::GetWindowTags,
                    2,
                >::new([
                    tags as u32,
                    (tags >> 32) as u32,
                ])))
            }
            W::SetEventMask(request) => {
                self.mach_window(key, |mach| mach.event_mask = request.mask);
                reply(done::<sugarplum_mig::window::SetWindowEventMask>())
            }
            W::SetResolution(request) => {
                apply(
                    self,
                    ClientMessage::WindowResolution {
                        wid: request.wid,
                        resolution: request.resolution,
                    },
                    fx,
                );
                reply(done::<sugarplum_mig::window::SetWindowResolution>())
            }
            W::GetResolution(_) => {
                let resolution = self
                    .windows
                    .get(key)
                    .map_or_else(|| PixelScale::new(1.0), |win| win.resolution);
                reply(ReplyMessage::encode(&ResolutionReply { resolution }))
            }
            W::SetHasAlpha(request) => {
                apply(
                    self,
                    ClientMessage::WindowOpacity {
                        wid: request.wid,
                        opaque: !request.has_alpha,
                    },
                    fx,
                );
                reply(done::<sugarplum_mig::window::SetWindowHasAlpha>())
            }
            W::GetHasAlpha(_) => {
                let has_alpha = self.windows.get(key).is_some_and(Window::has_alpha);
                reply(ReplyMessage::encode(&BoolReply::<
                    sugarplum_mig::window::GetWindowHasAlpha,
                >::new(has_alpha)))
            }
            // Provisional: 4 in 12 of 12 recorded replies.
            W::GetDepth(_) => reply(ReplyMessage::encode(&WordsReply::<
                sugarplum_mig::window::GetWindowDepth,
                1,
            >::new([4]))),
            W::IsOrderedIn(_) => {
                // The window's ordered state, not whether it is drawn: a window fading out is still drawn and not ordered in.
                let ordered = self.windows.get(key).is_some_and(Window::is_ordered_in);
                reply(ReplyMessage::encode(&BoolReply::<
                    sugarplum_mig::window::WindowIsOrderedIn,
                >::new(ordered)))
            }
            W::SetOneShot(request) => {
                self.mach_window(key, |mach| mach.one_shot = request.one_shot);
                reply(done::<sugarplum_mig::window::SetWindowIsOneShot>())
            }
            W::SetColorProfile(request) => {
                self.mach_window(key, |mach| mach.color_space = request.color_space);
                reply(done::<sugarplum_mig::window::SetWindowColorProfile>())
            }
            W::GetColorProfile(_) => {
                let space = self
                    .windows
                    .get(key)
                    .map_or(DEFAULT_COLOR_SPACE, |win| win.mach.color_space);
                reply(ReplyMessage::encode(&WordsReply::<
                    sugarplum_mig::window::GetWindowColorProfile,
                    1,
                >::new([space.0])))
            }
            W::EnableOcclusion(request) => {
                self.mach_window(key, |mach| mach.occlusion_notifications = request.enable);
                // False in 8 of 8: nothing says the window is occluded, and nothing is notified yet.
                reply(ReplyMessage::encode(&BoolReply::<
                    sugarplum_mig::window::PackagesEnableWindowOcclusionNotifications,
                >::new(false)))
            }
            // Provisional: the group is empty in 206 of 218 recorded replies (`goal27-mig-paired*`); in the other 12 it holds one
            // window, which is not the one asked about in the 6 of them whose region the recording kept (0x49 gives 0x4b,
            // 0x4a gives 0x4c). Which windows join a group is not known, so the answer is the empty group.
            W::MovementGroup(_) => reply(ReplyMessage::encode(&MovementGroupReply {
                windows: Vec::new(),
            })),
            W::SetProperty(request) => {
                tracing::debug!(wid = request.wid.0, key = %request.key, "SetWindowProperty");
                match (request.key.as_str(), &request.value) {
                    ("kCGSWindowTitle", PropertyValue::String(title)) => {
                        apply(
                            self,
                            ClientMessage::Title {
                                wid: request.wid,
                                title: title.clone(),
                            },
                            fx,
                        );
                    }
                    (name, value) => {
                        let flag = if let PropertyValue::Bool(flag) = value {
                            Some(*flag)
                        } else {
                            None
                        };
                        let seconds = if let PropertyValue::Real(real) = value {
                            Some(*real)
                        } else {
                            None
                        };
                        if let Some(property) = FadeProperty::from_property(name, flag, seconds) {
                            apply(
                                self,
                                ClientMessage::WindowFade {
                                    wid: request.wid,
                                    property,
                                },
                                fx,
                            );
                        }
                    }
                }
                self.mach_window(key, |mach| {
                    mach.properties.insert(request.key, request.value);
                });
                reply(done::<sugarplum_mig::window::SetWindowProperty>())
            }
            W::Owner(request) => match self.windows.find(request.wid) {
                Some(win) => reply(ReplyMessage::encode(&WordsReply::<
                    sugarplum_mig::window::GetWindowOwner,
                    3,
                >::new([
                    win.owner.0,
                    0x1_0000,
                    1,
                ]))),
                None => reply(status_reply(
                    sugarplum_mig::window::GetWindowOwner::ID,
                    ReturnCode::CG_FAILURE,
                )),
            },
            // Provisional: all ones in 2 of 2 replies, which reads as "no managed display".
            W::ManagedDisplay(_) => reply(ReplyMessage::encode(&WordsReply::<
                sugarplum_mig::window::CopyManagedDisplayForWindow,
                4,
            >::new([u32::MAX; 4]))),
            W::MoveOnSeed(request) => {
                // As the overlay's SLSMoveWindowOnMatchingDisplayChangedSeed: move, and only while the seed is current.
                if request.seed == self.display_changed_seed {
                    apply(
                        self,
                        ClientMessage::Move {
                            wid: request.wid,
                            origin: request.point,
                        },
                        fx,
                    );
                }
                reply(done::<
                    sugarplum_mig::window::MoveWindowOnMatchingDisplayChangedSeed,
                >())
            }
            W::ShadowParameters(request) => {
                self.mach_window(key, |mach| {
                    mach.shadow_parameters = [
                        request.w0, request.w1, request.w2, request.w3, request.w4, request.w5,
                        request.w6,
                    ];
                });
                reply(done::<
                    sugarplum_mig::window::SetWindowShadowParametersWithStretch,
                >())
            }
            W::ActiveShadow(request) => {
                self.mach_window(key, |mach| mach.active_shadow = request.active);
                reply(done::<sugarplum_mig::window::WindowSetActiveShadowLegacy>())
            }
            W::KeyAppearance(request) => {
                self.mach_window(key, |mach| mach.key_appearance = request.key);
                reply(done::<sugarplum_mig::window::SetWindowHasKeyAppearance>())
            }
            W::MainAppearance(request) => {
                self.mach_window(key, |mach| mach.main_appearance = request.main);
                reply(done::<sugarplum_mig::window::SetWindowHasMainAppearance>())
            }
            W::ShadowProperties(request) => {
                self.mach_window(key, |mach| mach.shadow_properties = request.plist);
                reply(done::<sugarplum_mig::window::WindowSetShadowProperties>())
            }
            W::CornerMask(request) => {
                self.mach_window(key, |mach| {
                    mach.corner_mask = Some((request.parameters, request.mask))
                });
                reply(done::<sugarplum_mig::window::SetWindowCornerMask>())
            }
            W::SetRegion(request) => {
                self.mach_window(key, |mach| {
                    mach.regions.insert(request.name, request.region);
                });
                reply(done::<sugarplum_mig::window::SetWindowRegionInline>())
            }
            W::DeleteRegion(request) => {
                self.mach_window(key, |mach| {
                    mach.regions.remove(&request.name);
                });
                reply(done::<sugarplum_mig::window::DeleteWindowRegion>())
            }
            // As the overlay's SLSOrderFrontConditionally: order the window in front whatever the argument, which is 0
            // at launch and an event timestamp later (docs/internals/events-and-menus.md); whether WindowServer skips
            // a stale one is not established.
            W::OrderFront(request) => {
                apply(
                    self,
                    ClientMessage::Order {
                        wid: request.wid,
                        place: sugarplum_models::OrderPlace::Above,
                        relative_to: WindowId::NONE,
                    },
                    fx,
                );
                reply(done::<sugarplum_mig::window::OrderFrontConditionally>())
            }
            // `SLSDoDeferredOrdering`, as the socket path's `DeferredOrdering`.
            W::DeferredOrdering(request) => {
                apply(
                    self,
                    ClientMessage::DeferredOrdering { wid: request.wid },
                    fx,
                );
                reply(done::<sugarplum_mig::window::DoDeferredOrdering>())
            }
            W::Constraints(request) => {
                self.mach_window(key, |mach| {
                    mach.constraints = [
                        request.w0,
                        request.w1,
                        request.w2,
                        request.w3,
                        request.w4,
                        request.w5,
                        request.w6,
                        request.w7,
                        request.w8,
                        request.w9,
                        request.w10,
                        request.w11,
                    ];
                });
                reply(done::<sugarplum_mig::window::PackagesSetWindowConstraints>())
            }
            // Stored and acknowledged: the menu bar description is not decoded, so the server's menu bar does not change
            // (the owner draws no title highlight yet). What is missing is the layout of the 116-byte array and body.
            W::MenuBars(request) => {
                tracing::debug!(
                    body = request.body.len(),
                    array = request.array.len(),
                    "SetMenuBars stored, not decoded"
                );
                reply(done::<sugarplum_mig::window::SetMenuBars>())
            }
            // Provisional: nothing says what it reorders.
            W::Reorder(_) => reply(done::<sugarplum_mig::window::ReorderWindows>()),
            W::DeleteProperty(request) => {
                tracing::debug!(wid = request.wid.0, key = %request.key, "DeleteWindowProperty");
                // Deleting a property the server acts on puts that state back to its default through the setter's own function.
                let reset = match request.key.as_str() {
                    "kCGSWindowTitle" => Some(ClientMessage::Title {
                        wid: request.wid,
                        title: String::new(),
                    }),
                    "FadeOnOrderOut" => Some(ClientMessage::WindowFade {
                        wid: request.wid,
                        property: FadeProperty::OnOrderOut(false),
                    }),
                    "FadeDuration" => Some(ClientMessage::WindowFade {
                        wid: request.wid,
                        property: FadeProperty::DurationMs(0),
                    }),
                    _ => None,
                };
                if let Some(message) = reset {
                    apply(self, message, fx);
                }
                self.mach_window(key, |mach| {
                    mach.properties.remove(&request.key);
                });
                reply(done::<sugarplum_mig::window::DeleteWindowProperty>())
            }
        }
    }

    /// The limit (see [`crate::limits`]) that a request would pass, if any.
    fn over_window_limit(
        &self,
        client: ConnectionId,
        key: crate::window::WindowKey,
        call: &WindowCall,
    ) -> Option<&'static str> {
        use crate::limits::{
            MAX_BLOB_BYTES, MAX_NAMED_REGIONS_PER_WINDOW, MAX_PROPERTIES_PER_CONNECTION,
            MAX_PROPERTIES_PER_WINDOW, MAX_PROPERTY_BYTES,
        };
        use WindowCall as W;
        let region_bytes = |region: &sugarplum_mig::region::Region<
            sugarplum_models::WindowLocal,
        >| { region.encode().len() };
        let mach = self.windows.get(key).map(|win| &win.mach);
        match call {
            W::SetProperty(request) => {
                let size = match &request.value {
                    PropertyValue::Other(bytes) => bytes.len(),
                    PropertyValue::String(text) => text.len(),
                    PropertyValue::Bool(_) | PropertyValue::Real(_) => 8,
                };
                let held = mach.map_or(0, |mach| mach.properties.len());
                let new = mach.is_some_and(|mach| !mach.properties.contains_key(&request.key));
                let on_connection: usize = self
                    .windows
                    .iter()
                    .filter(|win| win.owner == client)
                    .map(|win| win.mach.properties.len())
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
                let new = mach.is_some_and(|mach| !mach.regions.contains_key(&request.name));
                let held = mach.map_or(0, |mach| mach.regions.len());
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

    /// Change what only Apple's SkyLight sets on a window.
    fn mach_window(
        &mut self,
        key: crate::window::WindowKey,
        change: impl FnOnce(&mut crate::window::MachWindow),
    ) {
        if let Some(win) = self.windows.get_mut(key) {
            change(&mut win.mach);
        }
    }
}

/// The message id of a decoded request, for the status a refusal answers with.
fn request_id(call: &WindowCall) -> sugarplum_models::MessageId {
    // The request's header says it; every typed request encodes with its own id.
    sugarplum_mig::message::Message::parse(&call.encode())
        .map_or(sugarplum_models::MessageId(0), |message| message.header.id)
}
