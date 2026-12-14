//! SkyLight client-side implementation.

pub mod display;
pub mod event_queue;
pub mod space;
use a4d_base::{
    AquaIpcMsg, DisplayConfig, FRAME_LEN, SOCKET_PATH, darling_host_path,
    protocol::{AppPolicy, ClientMessage, Connected, ReplyBody, ServerMessage},
};
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

struct Connection {
    stream: UnixStream,
    replies: Receiver<(ServerMessage, Vec<u8>)>,
}

#[derive(Default)]
pub struct Client {
    connection: Option<Connection>,
    connection_id: Option<u32>,
    display: Option<DisplayConfig>,
    sequence: u32,
    warned: bool,
    sent_open_application: bool,
}

impl Client {
    pub const fn new() -> Self {
        Self {
            connection: None,
            connection_id: None,
            display: None,
            sequence: 0,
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
        let frame = message.encode(std::process::id(), 0);
        self.send_frame(frame, &[], on_input, open_application, app_policy);
    }

    fn send_frame(
        &mut self,
        message: AquaIpcMsg,
        payload: &[u8],
        on_input: impl FnMut(ServerMessage) + Send + 'static,
        open_application: impl FnOnce(),
        app_policy: impl FnOnce() -> AppPolicy,
    ) {
        let pid = message.pid;
        if self.connection.is_none() {
            let path = socket_path();
            match connect(&path, pid, on_input) {
                Ok(mut connection) => {
                    self.warned = false;
                    // The policy goes first, before any window message can activate the app.
                    let policy = app_policy();
                    tracing::info!(?policy, "app activation policy");
                    let hello = ClientMessage::AppPolicy(policy).encode(pid, 0);
                    if connection.stream.write_all(&hello.to_bytes()).is_err() {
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
                .write_all(&message.to_bytes())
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
        self.sequence = self.sequence.wrapping_add(1).max(1);
        let sequence = self.sequence;
        let frame = message.encode(std::process::id(), sequence);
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
        tracing::warn!(?message, seq = sequence, "WindowServer request lost");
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
    ) -> Option<u32> {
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
    pid: u32,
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

fn read_input(mut reader: impl Read, pid: u32, mut on_input: impl FnMut(ServerMessage, Vec<u8>)) {
    let mut bytes = [0; FRAME_LEN];
    while reader.read_exact(&mut bytes).is_ok() {
        let frame = AquaIpcMsg::from_bytes(&bytes);
        let Some(message) = ServerMessage::decode(&frame) else {
            continue;
        };
        // Another pid's payload still has to be consumed.
        let mut payload = Vec::new();
        if let ServerMessage::SpacesReply { len, .. } = message {
            let len = len as usize;
            if len > a4d_base::spaces::MAX_PAYLOAD_LEN {
                break;
            }
            payload.resize(len, 0);
            if reader.read_exact(&mut payload).is_err() {
                break;
            }
        }
        // Screenshot replies are for the screenshot tool, never for an app.
        if frame.pid == pid && !matches!(message, ServerMessage::Screenshot { .. }) {
            on_input(message, payload);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4d_base::{
        input::InputSnapshot,
        protocol::{InputAction, InputEvent},
    };

    fn motion(x: i32) -> ServerMessage {
        ServerMessage::Input(InputEvent {
            wid: 100,
            x,
            y: 18,
            modifiers: 0,
            action: InputAction::Motion,
            snapshot: InputSnapshot::default(),
        })
    }

    #[test]
    fn spaces_payload_does_not_consume_the_following_event() {
        let reply = |len| ServerMessage::SpacesReply {
            seq: 0,
            status: 0,
            len,
        };
        let mut frames = reply(80).encode(1).to_bytes().to_vec();
        frames.extend([0x7f; 80]);
        frames.extend(reply(3).encode(2).to_bytes());
        frames.extend(b"[1]");
        frames.extend(motion(0).encode(2).to_bytes());

        let mut received = Vec::new();
        read_input(frames.as_slice(), 2, |message, payload| {
            received.push((message.encode(2).to_bytes(), payload));
        });
        assert_eq!(
            received,
            [
                (reply(3).encode(2).to_bytes(), b"[1]".to_vec()),
                (motion(0).encode(2).to_bytes(), Vec::new())
            ]
        );
    }

    #[test]
    fn fragmented_input_and_wrong_pid() {
        let mut frames = motion(-5).encode(1).to_bytes().to_vec();
        frames.extend(motion(-5).encode(2).to_bytes());
        let mut received = Vec::new();
        struct Fragmented<'a>(&'a [u8]);
        impl Read for Fragmented<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let count = buffer.len().min(3);
                self.0.read(&mut buffer[..count])
            }
        }
        read_input(Fragmented(&frames), 2, |message, _| received.push(message));
        assert!(matches!(
            received[..],
            [ServerMessage::Input(InputEvent { x: -5, .. })]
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
