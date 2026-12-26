//! Requests waiting for their reply, and the one place a reply is built and sent.
//!
//! A pending request owns its reply right. It leaves the table only through [`Inner::complete`], which sends the
//! server's reply or `MIG_SERVER_DIED`; if that send fails the right is dropped, which wakes the client.

use std::sync::Arc;
use std::time::Duration;

use rustc_hash::FxHashSet;
use sugarplum_models::{MessageId, PortHandle, Seq};
use sugarplum_skylight_protocol_base::message::{self, DecodedReply, Disposition, MigError};
use sugarplum_sys::mach::{Destination, OutgoingMessage, ReplyRight};

use super::{ConnectionNumber, HeldRight, Inner, Origin, Pending, Stage, State, lock};

/// What a pending request is answered with.
pub(super) enum Completion<'a> {
    /// The compositor's reply payload.
    Reply(&'a [u8]),
    /// No reply will come: the compositor or the connection is gone.
    ServerDied,
}

/// What to do for one port descriptor of a reply, once every one has been found sound.
enum PortAction {
    /// A null port: nothing to carry.
    Null,
    /// A send right made from the session port.
    Session,
    /// A send right made from the connection's port, which is made first if it does not exist.
    Connection(ConnectionNumber),
    /// A client entry of a memory object, in the access the server asked for when it made it.
    Memory(PortHandle),
    /// The right behind a handle, moved out of the table or copied from it.
    Held { handle: PortHandle, moved: bool },
}

impl Inner {
    /// Answer a request with an error, if it has a reply right; if not, nothing is sent. The reply is not waited for.
    pub(super) fn answer_error(
        &self,
        reply: Option<ReplyRight>,
        request: MessageId,
        error: MigError,
    ) {
        let Some(reply) = reply else {
            return;
        };
        let bytes = message::error_reply(request, error);
        match OutgoingMessage::from_bytes(&bytes) {
            Ok(out) => {
                if let Err(error) = out.to(Destination::Reply(reply)).send(Duration::ZERO) {
                    tracing::debug!(%error, id = %request, "could not send an error reply");
                }
            }
            // Cannot happen for the relay's own error reply; the right is dropped with `reply`.
            Err(error) => tracing::warn!(%error, "could not build an error reply"),
        }
    }

    /// Take the pending request `token` of `origin` out of the table, if there is one: a reply from the wrong socket
    /// does not take another socket's request.
    pub(super) fn take_pending(&self, origin: Origin, token: Seq) -> Option<Pending> {
        let mut state = lock(&self.state);
        match state.pending.get(&token) {
            Some(pending) if pending.origin == origin => state.pending.remove(&token),
            _ => None,
        }
    }

    /// Every request pending on `origin`, taken out of the table.
    pub(super) fn drain_pending(state: &mut State, origin: Origin) -> Vec<Pending> {
        let tokens: Vec<Seq> = state
            .pending
            .iter()
            .filter(|(_, pending)| pending.origin == origin)
            .map(|(&token, _)| token)
            .collect();
        tokens
            .into_iter()
            .filter_map(|token| state.pending.remove(&token))
            .collect()
    }

    /// Finish a pending request: send the compositor's reply or `MIG_SERVER_DIED`, release the handles made for the
    /// request, and, if the request created a connection, open it or tear it down.
    pub(super) fn complete(self: &Arc<Self>, pending: Pending, how: Completion<'_>) {
        let Pending {
            reply,
            origin,
            id,
            mut transient,
        } = pending;
        let built = match how {
            Completion::Reply(payload) => self.build_reply(origin, payload, reply, &mut transient),
            Completion::ServerDied => Err(reply),
        };
        let (sent, opened) = match built {
            Ok((out, opened)) => {
                tracing::debug!(direction = "reply", id = %id.reply(), ?origin, "sending to the client");
                (out.send(Duration::ZERO), opened)
            }
            Err(reply) => {
                self.answer_error(Some(reply), id, MigError::ServerDied);
                (Ok(()), None)
            }
        };
        if let Err(error) = &sent {
            self.warn_once(origin, "could not send a reply; it was destroyed", error);
        }
        {
            let mut state = lock(&self.state);
            // A handle the reply moved out is no longer in `transient`: its slot may already hold another right.
            for handle in transient {
                state.handles.remove(handle);
            }
            // The first reply on a connection's socket is `NewConnectionPort`'s: the connection is open if it made the
            // port and the reply was sent, and is torn down if not.
            if let Origin::Connection(number) = origin
                && let Some(conn) = state.connections.get_mut(&number)
                && conn.stage == Stage::Opening
            {
                if sent.is_ok() && opened == Some(number) {
                    conn.stage = Stage::Open;
                } else {
                    drop(state);
                    self.close_connection(
                        number,
                        "the reply made no connection port or could not be sent",
                    );
                }
            }
        }
    }

    /// Build the reply to send for the compositor's `payload`. The first phase resolves every descriptor without
    /// changing anything; the second makes the regions and every right that is not moved, and only then moves held
    /// rights out of the table, a step that cannot fail. Any failure gives the reply right back, with nothing taken.
    /// A moved handle also leaves `transient`, the request's own handles, so that the request does not free it again.
    ///
    /// On success returns the message and the connection whose port it creates.
    fn build_reply(
        &self,
        origin: Origin,
        payload: &[u8],
        reply: ReplyRight,
        transient: &mut Vec<PortHandle>,
    ) -> Result<(OutgoingMessage, Option<ConnectionNumber>), ReplyRight> {
        let decoded = match message::decode_reply(payload) {
            Ok(decoded) => decoded,
            Err(error) => {
                self.warn_once(origin, "a reply that does not decode", &error);
                return Err(reply);
            }
        };
        let mut state = lock(&self.state);
        let actions = match Self::resolve(&state, origin, transient, &decoded) {
            Ok(actions) => actions,
            Err(why) => {
                drop(state);
                self.warn_once(origin, "a reply naming a port the relay cannot give", &why);
                return Err(reply);
            }
        };
        let Ok(mut out) = OutgoingMessage::from_bytes(&decoded.message) else {
            drop(state);
            self.warn_once(origin, "a reply that is not a whole message", &"");
            return Err(reply);
        };
        for region in &decoded.regions {
            if let Err(error) = out.region(region.index, &region.bytes) {
                drop(state);
                self.warn_once(origin, "could not allocate a region for a reply", &error);
                return Err(reply);
            }
        }
        let mut opened = None;
        let mut moves = Vec::new();
        for (port, action) in decoded.ports.iter().zip(actions) {
            let done: Result<(), ()> = match action {
                PortAction::Null => Ok(()),
                PortAction::Session => out.make_send(port.index, &self.session).map_err(|_| ()),
                PortAction::Connection(number) => {
                    opened = Some(number);
                    // The send right is made now and moved: the state lock does not outlive this function, and a
                    // right made by the message itself would need the port to stay alive until the send.
                    self.connection_port(&mut state, number)
                        .and_then(|conn_port| conn_port.make_send().ok())
                        .ok_or(())
                        .and_then(|right| out.move_right(port.index, right).map_err(|_| ()))
                }
                PortAction::Memory(handle) => state
                    .objects(origin)
                    .and_then(|objects| objects.get(&handle))
                    .and_then(|slot| slot.client_entry().ok())
                    .ok_or(())
                    .and_then(|right| out.move_right(port.index, right).map_err(|_| ())),
                PortAction::Held {
                    handle,
                    moved: false,
                } => match state.handles.get(handle) {
                    Some(HeldRight::Send(right)) => right
                        .clone_right()
                        .map_err(|_| ())
                        .and_then(|copy| out.move_right(port.index, copy).map_err(|_| ())),
                    _ => Err(()),
                },
                PortAction::Held {
                    handle,
                    moved: true,
                } => {
                    moves.push((port.index, handle));
                    Ok(())
                }
            };
            if done.is_err() {
                drop(state);
                self.warn_once(origin, "could not make a right for a reply", &"");
                return Err(reply);
            }
        }
        // Everything that can fail is done. `resolve` found each moved handle in the table, owned by this request or
        // connection, and named once, and the descriptor at its index is a port: neither step below fails.
        for (index, handle) in moves {
            match origin {
                Origin::Control => transient.retain(|&owned| owned != handle),
                Origin::Connection(number) => {
                    if let Some(conn) = state.connections.get_mut(&number) {
                        conn.handles.remove(&handle);
                    }
                }
            }
            let moved = match state.handles.remove(handle) {
                Some(HeldRight::Send(right)) => out.move_right(index, right),
                Some(HeldRight::Once(right)) => out.move_once(index, right),
                None => Ok(()),
            };
            if let Err(error) = moved {
                tracing::warn!(%error, %handle, "a moved right could not be put in a reply; it was released");
            }
        }
        Ok((out.to(Destination::Reply(reply)), opened))
    }

    /// First phase: every port descriptor of the reply is checked against the tables, which are not changed. A handle
    /// that does not exist, one that is neither the request's own (`transient`, on the control socket) nor its
    /// connection's, one moved twice or moved and copied, a memory handle used with a disposition that cannot carry
    /// it, or a connection port named from the control socket makes the whole reply unsendable. Handle slots are
    /// reused, so the ownership check is what keeps a stale handle from naming another client's right.
    fn resolve(
        state: &State,
        origin: Origin,
        transient: &[PortHandle],
        decoded: &DecodedReply,
    ) -> Result<Vec<PortAction>, &'static str> {
        let mut seen: FxHashSet<PortHandle> = FxHashSet::default();
        let mut actions = Vec::with_capacity(decoded.ports.len());
        for port in &decoded.ports {
            let handle = port.handle;
            let action = match handle {
                PortHandle::NULL => PortAction::Null,
                PortHandle::SESSION => match port.disposition {
                    Disposition::MakeSend => PortAction::Session,
                    _ => {
                        return Err(
                            "the session port with a disposition that does not make a send right",
                        );
                    }
                },
                PortHandle::CONNECTION => match origin {
                    Origin::Connection(number) if state.connections.contains_key(&number) => {
                        PortAction::Connection(number)
                    }
                    _ => return Err("the connection port named off a connection"),
                },
                handle if handle.is_reserved() => return Err("a reserved handle"),
                handle if handle.is_memory() => {
                    if !matches!(
                        port.disposition,
                        Disposition::MoveSend | Disposition::CopySend
                    ) {
                        return Err("a memory object with a disposition that cannot carry it");
                    }
                    let slot = match origin {
                        Origin::Control => state.control_memory.get(&handle),
                        Origin::Connection(number) => state
                            .connections
                            .get(&number)
                            .and_then(|conn| conn.memory.get(&handle)),
                    };
                    if slot.is_none() {
                        return Err("a memory object that does not exist");
                    }
                    PortAction::Memory(handle)
                }
                handle => {
                    if !seen.insert(handle) {
                        return Err("a handle named twice");
                    }
                    let owned = match origin {
                        Origin::Control => transient.contains(&handle),
                        Origin::Connection(number) => state
                            .connections
                            .get(&number)
                            .is_some_and(|conn| conn.handles.contains(&handle)),
                    };
                    if !owned {
                        return Err("a handle that is not the request's or its connection's");
                    }
                    let Some(held) = state.handles.get(handle) else {
                        return Err("a handle that does not exist");
                    };
                    match (held, port.disposition) {
                        (HeldRight::Send(_), Disposition::MoveSend) => PortAction::Held {
                            handle,
                            moved: true,
                        },
                        (HeldRight::Once(_), Disposition::MoveSendOnce) => PortAction::Held {
                            handle,
                            moved: true,
                        },
                        (HeldRight::Send(_), Disposition::CopySend) => PortAction::Held {
                            handle,
                            moved: false,
                        },
                        _ => return Err("a handle with a disposition its right does not have"),
                    }
                }
            };
            actions.push(action);
        }
        Ok(actions)
    }
}
