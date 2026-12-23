//! Client messages.

use sugarplum_models::{ConnectionId, Pid, Seq, WindowId};
use sugarplum_protocol::spaces::Error as SpaceError;
use sugarplum_protocol::transaction::{self, Operation};
use sugarplum_protocol::{
    BackgroundMask, ClientMessage, Connected, Header, Hit, PointerState, Reply, ServerMessage,
};

use crate::{Backings, Delivery, Effects, WindowServer, spaces};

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
        let mut fx = self.handle_message(client, header, message, payload);
        self.route_mach(&mut fx);
        fx
    }

    fn handle_message(
        &mut self,
        client: ConnectionId,
        header: Header,
        message: ClientMessage,
        payload: &[u8],
    ) -> Effects {
        if let ClientMessage::Present = message {
            return self.attach_presenter(client, header);
        }
        if let Some(&presenting) = self.presenters.get(&client) {
            return self.presenter_message(client, presenting, header, message);
        }
        if let ClientMessage::MachMemoryData { ok, .. } = message {
            // The relay answers a memory read; it names no process.
            return self.memory_data(client, header.seq, ok, payload);
        }
        if let ClientMessage::MachRequest { port, msgh_id, .. } = message {
            // A Mach request carries its sender's pid in its header. The relay's control socket carries requests of many
            // processes and has no pid of its own; a connection socket has the pid its `NewConnectionPort` named. So a
            // Mach request is checked against the socket's pid (if it has one) in `mach_request`, and binds none.
            return self.mach_request(client, header, port, msgh_id, payload);
        }
        // Every other message (the socket protocol) names the sender's process, which binds the socket to it.
        let mut fx = Effects::default();
        if self.identify(client, header.pid) {
            let changed = self.request(client, header, message, payload, &mut fx);
            fx.redraw |= changed;
        }
        fx
    }

    /// Check a message against its sender, apply it and reply. Returns whether
    /// the screen changed.
    fn request(
        &mut self,
        client: ConnectionId,
        Header { pid, seq }: Header,
        message: ClientMessage,
        payload: &[u8],
        fx: &mut Effects,
    ) -> bool {
        use ClientMessage as C;
        let registered = self.sessions.is_registered(client);
        // Replies need a sequence number, and most requests a registered socket.
        let request = registered && seq != Seq::default();
        let owned = self
            .windows
            .get((pid, message.wid()))
            .is_some_and(|win| win.owner == client);
        let mut changed = false;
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
                fx.deliveries.push(Delivery {
                    to: client,
                    pid,
                    message: ServerMessage::SpacesReply {
                        seq,
                        status,
                        len: payload.len() as u32,
                    },
                    payload,
                });
                return false;
            }
            C::Connect if seq != Seq::default() => {
                self.register_client(client, pid, None);
                ServerMessage::Reply(Reply::new(seq, &self.connected(client)))
            }
            C::Create {
                wid: WindowId::NONE,
                rect,
                backing_type,
            } if request => match self.create_window(client, pid, rect, backing_type, fx) {
                Some((assigned, screen_changed)) => {
                    changed = screen_changed;
                    let win = self.windows.get((pid, assigned)).expect("created window");
                    ServerMessage::Reply(Reply::new(seq, &win.geometry()))
                }
                None => ServerMessage::Reply(Reply::failed(seq)),
            },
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
                return false;
            }
            C::BackgroundMask { cid } if request => {
                let mask = self.background_mask(client, cid);
                ServerMessage::Reply(Reply::new(seq, &BackgroundMask { mask }))
            }
            C::MenuBars(record) => return self.set_menu_bar(client, pid, record, fx),
            C::DockBounds if request => ServerMessage::Reply(Reply::new(seq, &self.dock_bounds())),
            C::Transaction { .. } => {
                let operations = transaction::decode(payload);
                return self.transaction(client, pid, &operations, fx);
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
                fx.deliveries.push(Delivery {
                    to: client,
                    pid,
                    message: ServerMessage::OrderingGroup {
                        seq,
                        len: members.len() as u32,
                    },
                    payload: members,
                });
                return false;
            }
            C::AppPolicy(_)
            | C::ActivatePid { .. }
            | C::Screenshot { .. }
            | C::WindowList { .. } => {
                return self.apply(pid, seq, message, fx);
            }
            C::Shape { wid, .. } | C::Move { wid, .. } if request => {
                if owned {
                    changed = self.apply(pid, seq, message, fx);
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
                return self.apply(pid, seq, message, fx);
            }
            _ => return false,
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
        changed
    }

    /// What a socket is told when it connects: its id and the session's display.
    const fn connected(&self, client: ConnectionId) -> Connected {
        Connected {
            connection: client,
            display: self.display(),
        }
    }

    /// Make `client` the presenter of process `pid`'s windows. Refused (and the connection left as it is) unless the
    /// process has a Mach connection, `client` is neither registered as an app nor already a presenter (a presenter
    /// is bound once, to one pid), and no other connection presents for that process.
    fn attach_presenter(&mut self, client: ConnectionId, header: Header) -> Effects {
        let pid = header.pid;
        let mut fx = Effects::default();
        if pid != Pid::default()
            && self.sessions.has_mach_connection(pid)
            && !self.sessions.is_registered(client)
            && !self.presenters.contains_key(&client)
            && !self
                .presenters
                .values()
                .any(|&presenting| presenting == pid)
        {
            tracing::info!(cid = client.0, pid = pid.0, "presenter attached");
            self.presenters.insert(client, pid);
            // The presenter is told the session's display as a connecting socket is, in answer to its hello: the display's
            // scale decides the backing size a frame must have. It is sent nothing else but frame acknowledgements.
            if header.seq != Seq::default() {
                let connected = self.connected(client);
                fx.send(
                    client,
                    pid,
                    ServerMessage::Reply(Reply::new(header.seq, &connected)),
                );
            }
        } else {
            peer_warn!(
                self,
                client,
                "presenter refused",
                cid = client.0,
                pid = pid.0,
                "presenter refused"
            );
            if header.seq != Seq::default() {
                fx.send(client, pid, ServerMessage::Reply(Reply::failed(header.seq)));
            }
        }
        fx
    }

    /// What a presenter may send: frames of its own process's windows, and nothing else.
    fn presenter_message(
        &mut self,
        client: ConnectionId,
        presenting: Pid,
        header: Header,
        message: ClientMessage,
    ) -> Effects {
        let mut fx = Effects::default();
        // A flush for a window this server does not have is answered, not ignored: the presenter cannot see a window go,
        // and without the answer it would send the same frame for ever.
        if let ClientMessage::Flush { wid, .. } = message
            && header.pid == presenting
            && self.windows.get((presenting, wid)).is_none()
        {
            tracing::debug!(
                pid = presenting.0,
                wid = wid.0,
                "presenter flushed an unknown window"
            );
            fx.send(client, presenting, ServerMessage::WindowGone { wid });
            return fx;
        }
        if let ClientMessage::Flush { wid, .. } = message
            && header.pid == presenting
            && self.windows.get((presenting, wid)).is_some_and(|win| {
                // The window belongs to a Mach connection of the same process, never to a socket-path connection.
                self.sessions.pid_of(win.owner) == Some(presenting)
                    && self.sessions.is_mach(win.owner)
            })
        {
            if let ClientMessage::Flush {
                size,
                stride,
                generation,
                frame,
                ..
            } = message
            {
                tracing::debug!(
                    pid = presenting.0,
                    wid = message.wid().0,
                    width = size.width,
                    height = size.height,
                    stride = %stride,
                    generation,
                    frame,
                    buffer = %sugarplum_models::paths::backing(presenting, message.wid()).into_path_buf().display(),
                    "presenter frame for a window of its process"
                );
            }
            let accepted = self.apply(presenting, header.seq, message.clone(), &mut fx);
            fx.redraw = accepted;
            if accepted {
                self.client_backing_presented((presenting, message.wid()));
            }
            if !accepted {
                tracing::debug!(pid = presenting.0, "presenter frame refused");
            }
            // `apply` takes a frame only if it is the backing size of the window; say so, so the presenter can stop sending it.
            if accepted
                && let ClientMessage::Flush {
                    wid,
                    generation,
                    frame,
                    ..
                } = message
            {
                fx.send(
                    client,
                    presenting,
                    ServerMessage::FrameAccepted {
                        wid,
                        generation,
                        frame,
                    },
                );
            }
        } else {
            peer_warn!(
                self,
                client,
                "presenter message refused",
                cid = client.0,
                pid = header.pid.0,
                presenting = presenting.0,
                "presenter message refused"
            );
        }
        fx
    }

    /// The connection that presents for process `pid`, if any.
    pub(crate) fn presenter_of(&self, pid: Pid) -> Option<ConnectionId> {
        self.presenters
            .iter()
            .find_map(|(&client, &presenting)| (presenting == pid).then_some(client))
    }

    /// Tell the presenter of `pid` that its window `wid` no longer exists. Only a window of a Mach connection has a
    /// presenter (a socket-path app's pixels never go through one), so callers check that first.
    pub(crate) fn tell_presenter_gone(&self, pid: Pid, wid: WindowId, fx: &mut Effects) {
        if let Some(presenter) = self.presenter_of(pid) {
            fx.send(presenter, pid, ServerMessage::WindowGone { wid });
        }
    }

    /// Apply a transaction's operations in order, as one step: one `fx`, so nothing is drawn in
    /// between. Each goes through the code of the single request it stands for. Operations on
    /// windows the sender does not own are skipped.
    fn transaction(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        operations: &[Operation],
        fx: &mut Effects,
    ) -> bool {
        use ClientMessage as C;
        let mut changed = false;
        for &operation in operations {
            let wid = operation.wid();
            let key = (pid, wid);
            if !self.windows.get(key).is_some_and(|win| win.owner == client) {
                tracing::debug!(
                    pid = pid.0,
                    wid = wid.0,
                    ?operation,
                    "transaction operation skipped"
                );
                continue;
            }
            changed |= match operation {
                Operation::SetLevel { wid, level } => {
                    self.apply(pid, Seq::default(), C::Level { wid, level }, fx)
                }
                Operation::Order {
                    wid,
                    place,
                    relative,
                } => self.apply(
                    pid,
                    Seq::default(),
                    C::Order {
                        wid,
                        place,
                        relative_to: relative,
                    },
                    fx,
                ),
                Operation::OrderGroup {
                    place, relative, ..
                } => {
                    self.order_group(key, place, relative, fx);
                    true
                }
                Operation::Reset { .. } => {
                    // Big Sur's effect is unknown: this takes the window out of its group.
                    self.groups.detach_all(key);
                    false
                }
            };
        }
        tracing::debug!(
            pid = pid.0,
            operations = operations.len(),
            "transaction applied"
        );
        changed
    }
}
