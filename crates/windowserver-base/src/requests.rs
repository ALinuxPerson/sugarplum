//! Client messages.

use sugarplum_models::{ConnectionId, Pid, Seq, WindowId};
use sugarplum_protocol::spaces::Error as SpaceError;
use sugarplum_protocol::transaction::{self, Operation};
use sugarplum_protocol::{
    BackgroundMask, ClientMessage, Connected, Header, Hit, PointerState, Reply, ServerMessage,
};

use crate::{Backings, BufferOwner, Delivery, Effects, WindowServer, spaces};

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
                self.register(client, pid, BufferOwner::Client);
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

    /// Apply a transaction's operations in order, as one step: one `fx`, so nothing is drawn in
    /// between. Each goes through the code of the single request it stands for. Operations on
    /// windows the sender does not own are skipped. Shared by the socket protocol's `Transaction` and Apple's
    /// `TransactionCommitAsync`. Returns whether the screen changed.
    pub fn transaction(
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
