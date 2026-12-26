//! The socket protocol: its messages, handed to the methods that carry them out, and what only its clients are sent.

use sugarplum_models::{
    ConnectionId, Pid, ScreenshotError, ScreenshotFlags, Seq, StatusItemRegistration, WindowId,
};
use sugarplum_protocol::spaces::Error as SpaceError;
use sugarplum_protocol::transaction::{self, Operation};
use sugarplum_protocol::{
    AppPolicy, BackgroundMask, ClientMessage, Connected, FadeProperty, Header, Hit, PointerState,
    Reply, ServerMessage,
};

use crate::{
    Backings, BufferOwner, Effects, Event, ScreenshotRequest, WindowListRequest, WindowServer,
    screenshot, spaces, window_list,
};

impl Effects {
    /// Add a message with no payload.
    fn send(&mut self, to: ConnectionId, pid: Pid, message: ServerMessage) {
        self.events.push(Event::Message {
            to,
            pid,
            message,
            payload: Vec::new(),
        });
    }
}

impl<B: Backings> WindowServer<B> {
    /// Handle one message from a client. `payload` holds the bytes that followed
    /// its frame.
    pub fn handle(
        &mut self,
        client: ConnectionId,
        header: Header,
        message: ClientMessage,
        payload: &[u8],
    ) -> Effects {
        // A message names the sender's process, which binds the socket to it.
        let mut fx = Effects::default();
        if self.identify(client, header.pid) {
            self.request(client, header, message, payload, &mut fx);
        }
        fx
    }

    /// Check a message against its sender, carry it out and reply.
    fn request(
        &mut self,
        client: ConnectionId,
        Header { pid, seq }: Header,
        message: ClientMessage,
        payload: &[u8],
        fx: &mut Effects,
    ) {
        use ClientMessage as C;
        let registered = self.sessions.is_registered(client);
        // Replies need a sequence number, and most requests a registered socket.
        let request = registered && seq != Seq::default();
        let owned = self
            .windows
            .get((pid, message.wid()))
            .is_some_and(|win| win.owner == client);
        let connecting = matches!(message, C::Connect) && seq != Seq::default();
        let reply = match message {
            C::Spaces { .. } if seq != Seq::default() => {
                let result = if registered {
                    spaces::dispatch(&mut self.spaces, payload)
                } else {
                    Err(SpaceError::Transport)
                };
                let (status, payload) = match result {
                    Ok(payload) => (Ok(()), payload),
                    Err(error) => (Err(error), Vec::new()),
                };
                fx.events.push(Event::Message {
                    to: client,
                    pid,
                    message: ServerMessage::SpacesReply {
                        seq,
                        status,
                        len: payload.len() as u32,
                    },
                    payload,
                });
                return;
            }
            C::Connect if seq != Seq::default() => {
                self.register(client, pid, BufferOwner::Client);
                ServerMessage::Reply(Reply::new(seq, &self.connected(client)))
            }
            C::Create {
                wid: WindowId::NONE,
                rect,
                backing_type,
            } if request => {
                self.send_keyboard_layout(pid, fx);
                let assigned = self.create_window(client, pid, rect, backing_type, fx);
                let win = assigned.and_then(|assigned| self.windows.get((pid, assigned)));
                ServerMessage::Reply(win.map_or_else(
                    || Reply::failed(seq),
                    |win| Reply::new(seq, &win.geometry()),
                ))
            }
            C::WindowBounds { wid } | C::WindowMetadata { wid } if request => {
                ServerMessage::Reply(match self.windows.find(wid) {
                    Some(win) if matches!(message, C::WindowBounds { .. }) => {
                        Reply::new(seq, &win.geometry())
                    }
                    Some(win) => Reply::new(seq, &win.metadata()),
                    None => Reply::failed(seq),
                })
            }
            C::WindowAt { point } if request => {
                let hit = self
                    .window_at(point)
                    .and_then(|key| self.windows.get(key))
                    .map(|win| Hit {
                        wid: win.wid(),
                        owner: win.owner,
                        origin: win.rect.origin,
                    });
                ServerMessage::Reply(Reply::new(seq, &hit.unwrap_or_default()))
            }
            C::PointerState if request => {
                let state = PointerState {
                    position: self.pointer.position,
                    input: self.pointer.snapshot(None),
                    modifiers: self.keyboard.reported_modifiers(),
                };
                ServerMessage::Reply(Reply::new(seq, &state))
            }
            C::BackgroundEvents {
                cid,
                mask,
                keep_shape,
                ..
            } => {
                let rects = (!keep_shape).then(|| sugarplum_protocol::background::decode(payload));
                self.set_background(client, cid, mask, rects, fx);
                return;
            }
            C::BackgroundMask { cid } if request => {
                let mask = self.background_mask(client, cid);
                ServerMessage::Reply(Reply::new(seq, &BackgroundMask { mask }))
            }
            C::MenuBars(record) => {
                self.set_menu_bar(client, pid, record, fx);
                return;
            }
            C::DockBounds if request => ServerMessage::Reply(Reply::new(seq, &self.dock_bounds())),
            C::Transaction { .. } => {
                let operations = transaction::decode(payload);
                self.transaction(client, pid, &operations, fx);
                return;
            }
            C::CopyOrderingGroup { wid } if request => {
                let key = (pid, wid);
                let members = if owned {
                    self.groups
                        .descendants(key)
                        .into_iter()
                        .filter(|&member| self.windows.contains(member))
                        .flat_map(|member| member.1.0.to_le_bytes())
                        .collect()
                } else {
                    Vec::new()
                };
                fx.events.push(Event::Message {
                    to: client,
                    pid,
                    message: ServerMessage::OrderingGroup {
                        seq,
                        len: members.len() as u32,
                    },
                    payload: members,
                });
                return;
            }
            C::AppPolicy(_)
            | C::ActivatePid { .. }
            | C::Screenshot { .. }
            | C::WindowList { .. } => {
                self.carry_out(pid, seq, message, fx);
                return;
            }
            C::Shape { wid, .. } | C::Move { wid, .. } if request => {
                if owned {
                    self.carry_out(pid, seq, message, fx);
                    let win = self.windows.get((pid, wid)).expect("owned window");
                    ServerMessage::FrameReply(Reply::new(seq, &win.geometry()))
                } else {
                    ServerMessage::Reply(Reply::failed(seq))
                }
            }
            C::Order { .. }
            | C::DeferredOrdering { .. }
            | C::AddToOrderingGroup { .. }
            | C::RemoveFromOrderingGroup { .. }
            | C::Title { .. }
            | C::Flush { .. }
            | C::Release { .. }
            | C::Level { .. }
            | C::StatusItem { .. }
            | C::WindowFade { .. }
            | C::WindowOpacity { .. }
            | C::WindowResolution { .. }
            | C::WindowTags { .. }
                if owned =>
            {
                self.carry_out(pid, seq, message, fx);
                return;
            }
            _ => return,
        };
        fx.send(client, pid, reply);
        if connecting {
            // A client starts with the input state as it is, behind the reply it is waiting for.
            let (buttons, modifiers) = self.input_state();
            fx.send(
                client,
                pid,
                ServerMessage::InputState { buttons, modifiers },
            );
        }
    }

    /// What a socket is told when it connects: its id and the session's display.
    const fn connected(&self, client: ConnectionId) -> Connected {
        Connected {
            connection: client,
            display: self.display(),
        }
    }

    /// Carry out a message that its sender may send. `seq` numbers the answer of the two that are answered later.
    fn carry_out(&mut self, pid: Pid, seq: Seq, message: ClientMessage, fx: &mut Effects) {
        use ClientMessage as C;
        self.send_keyboard_layout(pid, fx);
        let key = (pid, message.wid());
        match message {
            C::StatusItem {
                registered: true, ..
            } => self.add_status_item(key, StatusItemRegistration::default(), true, fx),
            C::StatusItem {
                registered: false, ..
            } => self.remove_status_item(key, fx),
            C::AppPolicy(policy) => {
                let ui_element = policy == AppPolicy::UiElement;
                tracing::info!(pid = pid.0, ui_element, "app policy");
                self.sessions.set_ui_element(pid, ui_element);
            }
            C::Shape {
                rect,
                keep_origin: true,
                ..
            } => self.resize_window(key, rect.size, fx),
            C::Shape { rect, .. } => self.shape_window(key, rect, fx),
            C::Move { origin, .. } => self.move_window(key, origin, fx),
            C::Order {
                place, relative_to, ..
            } => self.order_window(key, place, relative_to, fx),
            C::Title { title, .. } => self.set_window_title(key, title, fx),
            C::Flush {
                size,
                stride,
                generation,
                frame,
                ..
            } => fx.redraw |= self.flush_window(key, size, stride, generation, frame),
            C::Release { .. } => self.release_window(key, fx),
            C::Level { level, .. } => self.set_window_level(key, level, fx),
            C::WindowFade { property, .. } => match property {
                FadeProperty::OnOrderOut(fades) => self.set_fade_on_order_out(key, fades),
                FadeProperty::Duration(duration) => self.set_fade_duration(key, duration),
            },
            C::WindowOpacity { opaque, .. } => self.set_window_opaque(key, opaque),
            C::WindowResolution { resolution, .. } => {
                self.set_window_resolution(key, resolution, fx);
            }
            C::WindowTags { mask, clear, .. } => self.set_window_tags(key, mask, clear),
            C::AddToOrderingGroup {
                parent, ordering, ..
            } => self.add_to_ordering_group(key, parent, ordering),
            C::RemoveFromOrderingGroup { .. } => self.remove_from_ordering_group(key),
            C::DeferredOrdering { .. } => self.complete_pending_click(key, fx),
            C::ActivatePid { target, options } => self.request_activation(pid, target, options, fx),
            C::Screenshot { name, flags } => self.request_screenshot(pid, seq, name, flags, fx),
            C::WindowList { name } => self.request_window_list(pid, seq, name, fx),
            C::Connect
            | C::Create { .. }
            | C::WindowBounds { .. }
            | C::WindowAt { .. }
            | C::WindowMetadata { .. }
            | C::Spaces { .. }
            | C::PointerState
            | C::BackgroundEvents { .. }
            | C::BackgroundMask { .. }
            | C::MenuBars(_)
            | C::Transaction { .. }
            | C::CopyOrderingGroup { .. }
            | C::MachRequest { .. }
            | C::MachMemoryData { .. }
            | C::MachFrontAppReported { .. }
            | C::Present
            | C::DockBounds => unreachable!("`request` handles it"),
        }
    }

    /// Send a process the keyboard layout with its first message.
    fn send_keyboard_layout(&mut self, pid: Pid, fx: &mut Effects) {
        if self.sessions.needs_layout(pid) {
            let name = self.config.keyboard_layout.clone();
            tracing::info!(pid = pid.0, layout = %name, "sending keyboard layout");
            self.notify(pid, ServerMessage::KeyboardLayout { name }, fx);
        }
    }

    /// Tell every client the buttons and modifiers, ahead of the events in `fx`: a client reads them while it handles the event
    /// that changed them.
    pub(crate) fn broadcast_input_state(&self, fx: &mut Effects) {
        let (buttons, modifiers) = self.input_state();
        let states: Vec<Event> = self
            .sessions
            .registered()
            .map(|(to, pid)| Event::Message {
                to,
                pid,
                message: ServerMessage::InputState { buttons, modifiers },
                payload: Vec::new(),
            })
            .collect();
        tracing::debug!(
            buttons = buttons.bits(),
            modifiers = modifiers.bits(),
            recipients = states.len(),
            "input state"
        );
        fx.events.splice(0..0, states);
    }

    /// Apply a transaction's operations in order, as one step: one `fx`, so nothing is drawn in
    /// between. Operations on windows the sender may not change are skipped.
    fn transaction(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        operations: &[Operation],
        fx: &mut Effects,
    ) {
        for &operation in operations {
            let key = (pid, operation.wid());
            if !self.may_change_window(client, pid, key.1) {
                tracing::debug!(
                    pid = pid.0,
                    wid = key.1.0,
                    ?operation,
                    "transaction operation skipped"
                );
                continue;
            }
            match operation {
                Operation::SetLevel { level, .. } => self.set_window_level(key, level, fx),
                Operation::Order {
                    place, relative, ..
                } => self.order_window(key, place, relative, fx),
                Operation::OrderGroup {
                    place, relative, ..
                } => self.order_group(key, place, relative, fx),
                Operation::Reset { .. } => self.leave_ordering_group(key),
            }
        }
        tracing::debug!(
            pid = pid.0,
            operations = operations.len(),
            "transaction applied"
        );
    }

    /// Ask the caller for a screenshot.
    fn request_screenshot(
        &self,
        pid: Pid,
        seq: Seq,
        name: String,
        flags: ScreenshotFlags,
        fx: &mut Effects,
    ) {
        if screenshot::valid_name(&name) {
            fx.events.push(Event::Screenshot(ScreenshotRequest {
                pid,
                seq,
                name,
                flags,
            }));
        } else {
            tracing::warn!("screenshot failed name={name:?} error=invalid name");
            self.reply_screenshot(pid, seq, Err(ScreenshotError::Name), (0, 0), fx);
        }
    }

    /// Ask the caller to write the window list.
    fn request_window_list(&self, pid: Pid, seq: Seq, name: String, fx: &mut Effects) {
        if window_list::valid_name(&name) {
            let (list, count) = self.window_list();
            fx.events.push(Event::WindowList(WindowListRequest {
                pid,
                seq,
                name,
                json: list.to_string(),
                count,
            }));
        } else {
            tracing::warn!("window list failed name={name:?} error=invalid name");
            let reply = ServerMessage::WindowList {
                seq,
                result: Err(ScreenshotError::Name),
                count: 0,
            };
            self.notify(pid, reply, fx);
        }
    }

    /// Answer a screenshot request.
    pub fn complete_screenshot(
        &mut self,
        pid: Pid,
        seq: Seq,
        result: Result<(), ScreenshotError>,
        size: (u32, u32),
    ) -> Effects {
        let mut fx = Effects::default();
        self.reply_screenshot(pid, seq, result, size, &mut fx);
        fx
    }

    fn reply_screenshot(
        &self,
        pid: Pid,
        seq: Seq,
        result: Result<(), ScreenshotError>,
        size: (u32, u32),
        fx: &mut Effects,
    ) {
        let reply = ServerMessage::Screenshot {
            seq,
            result,
            width: size.0,
            height: size.1,
        };
        self.notify(pid, reply, fx);
    }

    /// Answer a window list request.
    pub fn complete_window_list(
        &mut self,
        request: &WindowListRequest,
        result: Result<(), ScreenshotError>,
    ) -> Effects {
        let mut fx = Effects::default();
        let reply = ServerMessage::WindowList {
            seq: request.seq,
            result,
            count: request.count,
        };
        self.notify(request.pid, reply, &mut fx);
        fx
    }

    /// Send an app a message it did not ask for.
    fn notify(&self, pid: Pid, message: ServerMessage, fx: &mut Effects) {
        if let Some(to) = self.sessions.client_for(pid) {
            fx.send(to, pid, message);
        }
    }
}
