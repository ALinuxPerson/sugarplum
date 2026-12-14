//! SkyLight client-side implementation.

pub mod display;
pub mod event_queue;
pub mod space;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use sugarplum_models::paths::{SOCKET_PATH, darling_host_path};
use sugarplum_models::{ConnectionId, DisplayConfig, Pid, Seq};
use sugarplum_protocol::{
    AppPolicy, ClientMessage, Connected, Encode, FRAME_LEN, Frame, FrameDecoder, Header, ReplyBody,
    ServerMessage,
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

struct Connection {
    stream: UnixStream,
    replies: Receiver<(ServerMessage, Vec<u8>)>,
}

#[derive(Default)]
pub struct Client {
    connection: Option<Connection>,
    connection_id: Option<ConnectionId>,
    display: Option<DisplayConfig>,
    sequence: Seq,
    warned: bool,
    sent_open_application: bool,
}

impl Client {
    pub const fn new() -> Self {
        Self {
            connection: None,
            connection_id: None,
            display: None,
            sequence: Seq(0),
            warned: false,
            sent_open_application: false,
        }
    }

    pub fn send(
        &mut self,
        message: ClientMessage,
        on_input: impl FnMut(ServerMessage) + Send + 'static,
        open_application: impl FnOnce(),
        app_policy: impl FnOnce() -> AppPolicy,
    ) {
        let frame = message.encode(Pid::current().into());
        self.send_frame(frame, &[], on_input, open_application, app_policy);
    }

    fn send_frame(
        &mut self,
        message: Frame,
        payload: &[u8],
        on_input: impl FnMut(ServerMessage) + Send + 'static,
        open_application: impl FnOnce(),
        app_policy: impl FnOnce() -> AppPolicy,
    ) {
        let pid = message.header().pid;
        if self.connection.is_none() {
            let path = socket_path();
            match connect(&path, pid, on_input) {
                Ok(mut connection) => {
                    self.warned = false;
                    // The policy goes first, before any window message can activate the app.
                    let policy = app_policy();
                    tracing::info!(?policy, "app activation policy");
                    let hello = ClientMessage::AppPolicy(policy).encode(pid.into());
                    if connection
                        .stream
                        .write_all(&<[u8; FRAME_LEN]>::from(hello))
                        .is_err()
                    {
                        let _ = connection.stream.shutdown(Shutdown::Both);
                        return;
                    }
                    self.connection = Some(connection);
                    tracing::info!("connected to aqua-windowserver socket {}", path.display());
                    if !self.sent_open_application
                        && std::env::var_os("A4D_SKYLIGHT_SEND_OPEN_APPLICATION").as_deref()
                            == Some("1".as_ref())
                    {
                        self.sent_open_application = true;
                        open_application();
                    }
                }
                Err(error) => {
                    if !self.warned {
                        tracing::warn!(path = %path.display(), %error, "aqua-windowserver connect deferred");
                        self.warned = true;
                    }
                }
            }
        }
        if let Some(connection) = &mut self.connection
            && connection
                .stream
                .write_all(&<[u8; FRAME_LEN]>::from(message))
                .and_then(|()| connection.stream.write_all(payload))
                .is_err()
        {
            self.disconnect();
        }
    }

    /// Send a request and read its reply. `None` if it failed or was lost.
    pub(crate) fn request<R: ReplyBody>(
        &mut self,
        message: ClientMessage,
        on_input: impl FnMut(ServerMessage) + Send + 'static,
        open_application: impl FnOnce(),
        app_policy: impl FnOnce() -> AppPolicy,
    ) -> Option<R> {
        match self.request_payload(message, &[], on_input, open_application, app_policy)? {
            (ServerMessage::Reply(reply) | ServerMessage::FrameReply(reply), _) => reply.body(),
            _ => None,
        }
    }

    pub(crate) fn request_payload(
        &mut self,
        message: ClientMessage,
        payload: &[u8],
        on_input: impl FnMut(ServerMessage) + Send + 'static,
        open_application: impl FnOnce(),
        app_policy: impl FnOnce() -> AppPolicy,
    ) -> Option<(ServerMessage, Vec<u8>)> {
        self.sequence = Seq(self.sequence.0.wrapping_add(1).max(1));
        let sequence = self.sequence;
        let frame = message.encode(Header {
            pid: Pid::current(),
            seq: sequence,
        });
        self.send_frame(frame, payload, on_input, open_application, app_policy);
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        let replies = &self.connection.as_ref()?.replies;
        while let Ok((reply, payload)) =
            replies.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            if reply.reply_seq() == Some(sequence) {
                return Some((reply, payload));
            }
        }
        tracing::warn!(?message, seq = sequence.0, "WindowServer request lost");
        // A create may have reached the server. Disconnect so it cleans up
        // the socket's windows even when the caller never got the new ID.
        self.disconnect();
        None
    }

    pub(crate) fn register(
        &mut self,
        on_input: impl FnMut(ServerMessage) + Send + 'static,
        open_application: impl FnOnce(),
        app_policy: impl FnOnce() -> AppPolicy,
    ) -> Option<ConnectionId> {
        if self.connection_id.is_none() {
            let Connected {
                connection,
                display: mode,
            } = self.request(
                ClientMessage::Connect,
                on_input,
                open_application,
                app_policy,
            )?;
            self.connection_id = Some(connection);
            if mode.width != 0 && mode.height != 0 {
                tracing::info!(
                    width = mode.width,
                    height = mode.height,
                    "received virtual display mode"
                );
                self.display = Some(mode);
            }
        }
        self.connection_id
    }

    fn disconnect(&mut self) {
        if let Some(connection) = self.connection.take() {
            let _ = connection.stream.shutdown(Shutdown::Both);
        }
        self.connection_id = None;
        self.display = None;
    }
}

fn socket_path() -> PathBuf {
    std::env::var_os("A4D_SKYLIGHT_WINDOWSERVER_SOCK")
        .filter(|path| !path.is_empty())
        .map_or_else(|| darling_host_path(Path::new(SOCKET_PATH)), PathBuf::from)
}

fn connect(
    path: &Path,
    pid: Pid,
    mut on_input: impl FnMut(ServerMessage) + Send + 'static,
) -> io::Result<Connection> {
    let stream = UnixStream::connect(path)?;
    stream.set_write_timeout(Some(REQUEST_TIMEOUT))?;
    let reader = stream.try_clone()?;
    let (reply_tx, replies) = mpsc::channel();
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    thread::Builder::new()
        .name("a4d-sky-ipc".into())
        .spawn(move || {
            tracing::dispatcher::with_default(&dispatch, || {
                read_input(reader, pid, |message, payload| match message {
                    ServerMessage::Reply(_) | ServerMessage::SpacesReply { .. } => {
                        let _ = reply_tx.send((message, payload));
                    }
                    ServerMessage::FrameReply(_) => {
                        on_input(message.clone());
                        let _ = reply_tx.send((message, payload));
                    }
                    _ => on_input(message),
                });
            });
        })?;
    Ok(Connection { stream, replies })
}

fn read_input(mut reader: impl Read, pid: Pid, mut on_input: impl FnMut(ServerMessage, Vec<u8>)) {
    let mut decoder = FrameDecoder::default();
    let mut chunk = [0; 4096];
    loop {
        let length = match reader.read(&mut chunk) {
            Ok(0) => return,
            Ok(length) => length,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        decoder.push(&chunk[..length]);
        loop {
            let packet = match decoder.next_packet::<ServerMessage>() {
                Ok(Some(packet)) => packet,
                Ok(None) => break,
                Err(error) => {
                    tracing::warn!(%error, "closing WindowServer connection");
                    return;
                }
            };
            let Ok(message) = packet.message else {
                continue;
            };
            // Screenshot replies are for the screenshot tool, never for an app.
            if packet.frame.header().pid == pid
                && !matches!(message, ServerMessage::Screenshot { .. })
            {
                on_input(message, packet.payload);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::{DesktopPoint, InputSnapshot, Modifiers, WindowId};
    use sugarplum_protocol::{InputAction, InputEvent};

    fn motion(x: i32) -> ServerMessage {
        ServerMessage::Input(InputEvent {
            wid: WindowId(100),
            position: DesktopPoint::new(x, 18),
            modifiers: Modifiers::empty(),
            action: InputAction::Motion,
            snapshot: InputSnapshot::default(),
        })
    }

    fn bytes(message: &ServerMessage, pid: u32) -> [u8; FRAME_LEN] {
        message.encode(Pid(pid).into()).into()
    }

    #[test]
    fn spaces_payload_does_not_consume_the_following_event() {
        let reply = |len| ServerMessage::SpacesReply {
            seq: Seq(0),
            status: Ok(()),
            len,
        };
        let mut frames = bytes(&reply(80), 1).to_vec();
        frames.extend([0x7f; 80]);
        frames.extend(bytes(&reply(3), 2));
        frames.extend(b"[1]");
        frames.extend(bytes(&motion(0), 2));

        let mut received = Vec::new();
        read_input(frames.as_slice(), Pid(2), |message, payload| {
            received.push((bytes(&message, 2), payload));
        });
        assert_eq!(
            received,
            [
                (bytes(&reply(3), 2), b"[1]".to_vec()),
                (bytes(&motion(0), 2), Vec::new())
            ]
        );
    }

    #[test]
    fn fragmented_input_and_wrong_pid() {
        let mut frames = bytes(&motion(-5), 1).to_vec();
        frames.extend(bytes(&motion(-5), 2));
        let mut received = Vec::new();
        struct Fragmented<'a>(&'a [u8]);
        impl Read for Fragmented<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let count = buffer.len().min(3);
                self.0.read(&mut buffer[..count])
            }
        }
        read_input(Fragmented(&frames), Pid(2), |message, _| {
            received.push(message);
        });
        assert!(matches!(
            received[..],
            [ServerMessage::Input(InputEvent {
                position: DesktopPoint { x: -5, .. },
                ..
            })]
        ));
    }
}

#[cfg(target_os = "macos")]
pub mod bitmap;

#[cfg(target_os = "macos")]
pub mod surface;

#[cfg(target_os = "macos")]
pub mod window;

#[cfg(target_os = "macos")]
pub mod keymap;

#[cfg(target_os = "macos")]
pub mod input;

#[cfg(target_os = "macos")]
pub mod keyboard;

#[cfg(target_os = "macos")]
pub mod event;

#[cfg(target_os = "macos")]
mod appkit;

#[cfg(target_os = "macos")]
pub mod process;

#[cfg(target_os = "macos")]
pub mod runtime;

#[cfg(target_os = "macos")]
pub use appkit::{schedule_repaint, set_current_front};
