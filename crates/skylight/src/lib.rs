//! SkyLight client-side implementation.

pub mod display;
pub mod event_queue;
pub mod space;
use a4d_base::{
    AQUA_MAGIC, AquaIpcMsg, DisplayConfig, FRAME_LEN, OP_APP_POLICY, OP_CONNECT,
    OP_KEYBOARD_LAYOUT, OP_POINTER_MOTION, OP_REPLY, OP_REPLY_FRAME, OP_SPACES_REPLY, SOCKET_PATH,
    darling_host_path,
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
    replies: Receiver<(AquaIpcMsg, Vec<u8>)>,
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
        message: AquaIpcMsg,
        on_input: impl FnMut(AquaIpcMsg) + Send + 'static,
        open_application: impl FnOnce(),
        app_policy: impl FnOnce() -> i32,
    ) {
        self.send_payload(message, &[], on_input, open_application, app_policy);
    }

    fn send_payload(
        &mut self,
        mut message: AquaIpcMsg,
        payload: &[u8],
        on_input: impl FnMut(AquaIpcMsg) + Send + 'static,
        open_application: impl FnOnce(),
        app_policy: impl FnOnce() -> i32,
    ) {
        let pid = std::process::id();
        message.magic = AQUA_MAGIC;
        message.pid = pid;
        if self.connection.is_none() {
            let path = socket_path();
            match connect(&path, pid, on_input) {
                Ok(mut connection) => {
                    self.warned = false;
                    // The policy goes first, before any window message can activate the app.
                    let policy = app_policy();
                    tracing::info!(policy, "app activation policy");
                    let mut hello = AquaIpcMsg::new(OP_APP_POLICY);
                    hello.pid = pid;
                    hello.arg0 = policy;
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

    pub(crate) fn request(
        &mut self,
        message: AquaIpcMsg,
        on_input: impl FnMut(AquaIpcMsg) + Send + 'static,
        open_application: impl FnOnce(),
        app_policy: impl FnOnce() -> i32,
    ) -> Option<AquaIpcMsg> {
        let (reply, _) =
            self.request_payload(message, &[], on_input, open_application, app_policy)?;
        (reply.arg0 == 0).then_some(reply)
    }

    pub(crate) fn request_payload(
        &mut self,
        mut message: AquaIpcMsg,
        payload: &[u8],
        on_input: impl FnMut(AquaIpcMsg) + Send + 'static,
        open_application: impl FnOnce(),
        app_policy: impl FnOnce() -> i32,
    ) -> Option<(AquaIpcMsg, Vec<u8>)> {
        self.sequence = self.sequence.wrapping_add(1).max(1);
        message.seq = self.sequence;
        self.send_payload(message, payload, on_input, open_application, app_policy);
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        let replies = &self.connection.as_ref()?.replies;
        while let Ok((reply, payload)) =
            replies.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            if reply.seq == message.seq {
                return Some((reply, payload));
            }
        }
        tracing::warn!(
            op = message.op,
            seq = message.seq,
            "WindowServer request lost"
        );
        // A create may have reached the server. Disconnect so it cleans up
        // the socket's windows even when the caller never got the new ID.
        self.disconnect();
        None
    }

    pub(crate) fn register(
        &mut self,
        on_input: impl FnMut(AquaIpcMsg) + Send + 'static,
        open_application: impl FnOnce(),
        app_policy: impl FnOnce() -> i32,
    ) -> Option<u32> {
        if self.connection_id.is_none() {
            let reply = self.request(
                AquaIpcMsg::new(OP_CONNECT),
                on_input,
                open_application,
                app_policy,
            )?;
            self.connection_id = Some(reply.w);
            let config = DisplayConfig::read(&reply);
            if config.width != 0 && config.height != 0 {
                tracing::info!(
                    width = config.width,
                    height = config.height,
                    "received virtual display mode"
                );
                self.display = Some(config);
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
    mut on_input: impl FnMut(AquaIpcMsg) + Send + 'static,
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
                read_input(reader, pid, |message, payload| match message.op {
                    OP_REPLY | OP_SPACES_REPLY => {
                        let _ = reply_tx.send((message, payload));
                    }
                    OP_REPLY_FRAME => {
                        on_input(message);
                        let _ = reply_tx.send((message, payload));
                    }
                    _ => on_input(message),
                });
            });
        })?;
    Ok(Connection { stream, replies })
}

fn read_input(mut reader: impl Read, pid: u32, mut on_input: impl FnMut(AquaIpcMsg, Vec<u8>)) {
    let mut frame = [0; FRAME_LEN];
    while reader.read_exact(&mut frame).is_ok() {
        let message = AquaIpcMsg::from_bytes(&frame);
        if message.magic != AQUA_MAGIC {
            continue;
        }
        let mut payload = Vec::new();
        if message.op == OP_SPACES_REPLY {
            let len = message.w as usize;
            if len > a4d_base::spaces::MAX_PAYLOAD_LEN {
                break;
            }
            payload.resize(len, 0);
            if reader.read_exact(&mut payload).is_err() {
                break;
            }
        }
        if message.pid == pid
            && ((OP_POINTER_MOTION..=OP_KEYBOARD_LAYOUT).contains(&message.op)
                || matches!(
                    message.op,
                    a4d_base::OP_STATUS_FRAME | OP_REPLY | OP_REPLY_FRAME | OP_SPACES_REPLY
                ))
        {
            on_input(message, payload);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_payload_does_not_consume_the_following_event() {
        let mut reply = AquaIpcMsg::new(OP_SPACES_REPLY);
        reply.pid = 1;
        reply.w = 80;
        let mut frames = reply.to_bytes().to_vec();
        frames.extend([0x7f; 80]);
        reply.pid = 2;
        reply.w = 3;
        frames.extend(reply.to_bytes());
        frames.extend(b"[1]");
        let mut event = AquaIpcMsg::new(OP_POINTER_MOTION);
        event.pid = 2;
        frames.extend(event.to_bytes());

        let mut received = Vec::new();
        read_input(frames.as_slice(), 2, |message, payload| {
            received.push((message.op, payload));
        });
        assert_eq!(
            received,
            [
                (OP_SPACES_REPLY, b"[1]".to_vec()),
                (OP_POINTER_MOTION, Vec::new())
            ]
        );
    }

    #[test]
    fn fragmented_input_and_wrong_pid() {
        let mut message = AquaIpcMsg {
            magic: AQUA_MAGIC,
            op: OP_POINTER_MOTION,
            wid: 100,
            pid: 1,
            x: -5,
            y: 18,
            w: 0,
            h: 0,
            arg0: 0,
            seq: 0,
            text: [0; 24],
        };
        let mut frames = message.to_bytes().to_vec();
        message.pid = 2;
        frames.extend(message.to_bytes());
        let mut received = Vec::new();
        struct Fragmented<'a>(&'a [u8]);
        impl Read for Fragmented<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let count = buffer.len().min(3);
                self.0.read(&mut buffer[..count])
            }
        }
        read_input(Fragmented(&frames), 2, |msg, _| received.push(msg));
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].x, -5);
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
