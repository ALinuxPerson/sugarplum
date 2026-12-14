//! Client sockets: framing, send queues and the listener. What the messages mean
//! is [`sugarplum_windowserver_base`]'s business.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use sugarplum_models::ConnectionId;
use sugarplum_protocol::{
    ClientMessage, Encode, FRAME_LEN, FrameDecoder, InputAction, InputEvent, MAGIC, ServerMessage,
};
use sugarplum_windowserver_base::{Backings, Delivery, Effects, WindowServer};

/// The most messages a client may leave unread before it is disconnected.
const QUEUE_LIMIT: usize = 256;

/// A client's byte stream. Reads and writes must not block.
pub trait Transport: Read + Write {
    /// Stop the stream, so that the next read reports its end.
    fn close(&mut self);
}

impl Transport for UnixStream {
    fn close(&mut self) {
        let _ = self.shutdown(Shutdown::Both);
    }
}

struct Outgoing {
    frame: [u8; FRAME_LEN],
    payload: Vec<u8>,
    /// Pointer motion, which a newer motion event may replace while unsent.
    motion: bool,
}

struct Client<T> {
    stream: T,
    decoder: FrameDecoder,
    outgoing: VecDeque<Outgoing>,
    written: usize,
}

impl<T: Transport> Client<T> {
    fn queue(&mut self, delivery: Delivery) {
        let motion = matches!(
            delivery.message,
            ServerMessage::Input(InputEvent {
                action: InputAction::Motion,
                ..
            })
        );
        let frame = delivery.message.encode(delivery.pid.into()).into();
        if motion
            && self.outgoing.len() > usize::from(self.written != 0)
            && let Some(last) = self.outgoing.back_mut()
            && last.motion
        {
            last.frame = frame;
            return;
        }
        if self.outgoing.len() >= QUEUE_LIMIT {
            self.stream.close();
            return;
        }
        self.outgoing.push_back(Outgoing {
            frame,
            payload: delivery.payload,
            motion,
        });
    }

    /// Write as much of the queue as the stream takes.
    fn flush(&mut self) -> io::Result<()> {
        while let Some(Outgoing { frame, payload, .. }) = self.outgoing.front() {
            let remaining = if self.written < FRAME_LEN {
                &frame[self.written..]
            } else {
                &payload[self.written - FRAME_LEN..]
            };
            match self.stream.write(remaining) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => {
                    self.written += n;
                    if self.written == FRAME_LEN + payload.len() {
                        self.outgoing.pop_front();
                        self.written = 0;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

/// The connected clients' streams.
pub struct Clients<T> {
    map: BTreeMap<ConnectionId, Client<T>>,
}

impl<T> Default for Clients<T> {
    fn default() -> Self {
        Self {
            map: BTreeMap::new(),
        }
    }
}

impl<T: Transport> Clients<T> {
    pub fn add(&mut self, id: ConnectionId, stream: T) {
        self.map.insert(
            id,
            Client {
                stream,
                decoder: FrameDecoder::default(),
                outgoing: VecDeque::new(),
                written: 0,
            },
        );
        tracing::info!("client connected (total={})", self.map.len());
    }

    /// Queue a message. Replies are written at once, events on the next poll, so
    /// that newer pointer motion can still replace older.
    pub fn deliver(&mut self, delivery: Delivery) {
        let Some(client) = self.map.get_mut(&delivery.to) else {
            return;
        };
        let reply = matches!(
            delivery.message,
            ServerMessage::Reply(_)
                | ServerMessage::FrameReply(_)
                | ServerMessage::SpacesReply { .. }
                | ServerMessage::Screenshot { .. }
        );
        client.queue(delivery);
        if reply {
            // A failed write shows up again on the next poll, which disconnects.
            let _ = client.flush();
        }
    }

    /// Write what is queued, read what has arrived and let `server` handle it.
    /// The returned effects have no deliveries left in them.
    pub fn poll<B: Backings>(&mut self, server: &mut WindowServer<B>) -> Effects {
        let mut messages = Vec::new();
        let mut closed = Vec::new();
        let mut buffer = [0u8; 4096];
        for (&id, client) in &mut self.map {
            let mut disconnected = client.flush().is_err();
            while !disconnected {
                match client.stream.read(&mut buffer) {
                    Ok(0) => disconnected = true,
                    Ok(n) => {
                        client.decoder.push(&buffer[..n]);
                        loop {
                            let packet = match client.decoder.next_packet::<ClientMessage>() {
                                Ok(Some(packet)) => packet,
                                Ok(None) => break,
                                Err(error) => {
                                    tracing::warn!(%error, "closing client");
                                    disconnected = true;
                                    break;
                                }
                            };
                            let header = packet.frame.header();
                            if packet.frame.magic.get() == MAGIC
                                && server.identify(id, header.pid)
                                && let Ok(message) = packet.message
                            {
                                messages.push((id, header, message, packet.payload));
                            }
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) => {
                        tracing::debug!("client read closed: {e}");
                        disconnected = true;
                    }
                }
            }
            if disconnected {
                closed.push(id);
            }
        }

        for id in &closed {
            self.map.remove(id);
            tracing::info!("client disconnected (remaining={})", self.map.len());
        }
        let mut result = Effects::default();
        for id in closed {
            let effects = server.disconnect(id);
            self.apply(effects, &mut result);
        }
        for (id, header, message, payload) in messages {
            if self.map.contains_key(&id) {
                let effects = server.handle(id, header, message, &payload);
                self.apply(effects, &mut result);
            }
        }
        result
    }

    /// Deliver an event's messages and add the rest of its effects to `result`.
    fn apply(&mut self, effects: Effects, result: &mut Effects) {
        for delivery in effects.deliveries {
            self.deliver(delivery);
        }
        result.screenshots.extend(effects.screenshots);
        result.redraw |= effects.redraw;
    }
}

/// The listening socket and the clients on it.
pub struct IpcServer {
    listener: UnixListener,
    socket_path: PathBuf,
    pub clients: Clients<UnixStream>,
}

impl IpcServer {
    pub fn bind(socket_path: &Path) -> io::Result<Self> {
        if socket_path.exists() {
            let _ = fs::remove_file(socket_path);
        }
        if let Some(parent) = socket_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let listener = UnixListener::bind(socket_path)?;
        listener.set_nonblocking(true)?;
        fs::set_permissions(socket_path, fs::Permissions::from_mode(0o666))?;
        tracing::info!("listening on unix socket {}", socket_path.display());
        Ok(Self {
            listener,
            socket_path: socket_path.to_path_buf(),
            clients: Clients::default(),
        })
    }

    /// Accept new clients, then [`Clients::poll`].
    pub fn poll<B: Backings>(&mut self, server: &mut WindowServer<B>) -> Effects {
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if stream.set_nonblocking(true).is_ok()
                        && let Some(id) = server.connect()
                    {
                        self.clients.add(id, stream);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    tracing::warn!("accept error: {e}");
                    break;
                }
            }
        }
        self.clients.poll(server)
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket_path);
    }
}

#[cfg(test)]
mod tests;
