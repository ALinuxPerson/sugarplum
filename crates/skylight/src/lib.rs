//! SkyLight client-side implementation.

pub mod display;
pub mod event_queue;
pub mod space;
use a4d_base::{
    AQUA_MAGIC, AquaIpcMsg, FRAME_LEN, OP_APP_POLICY, OP_KEYBOARD_LAYOUT, OP_POINTER_MOTION, SOCKET_PATH,
    darling_host_path,
};
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread;

#[derive(Default)]
pub struct Client {
    stream: Option<UnixStream>,
    warned: bool,
    sent_open_application: bool,
}

impl Client {
    pub const fn new() -> Self {
        Self {
            stream: None,
            warned: false,
            sent_open_application: false,
        }
    }

    pub fn send(
        &mut self,
        mut message: AquaIpcMsg,
        on_input: impl FnMut(AquaIpcMsg) + Send + 'static,
        open_application: impl FnOnce(),
        app_policy: impl FnOnce() -> i32,
    ) {
        let pid = std::process::id();
        message.magic = AQUA_MAGIC;
        message.pid = pid;
        if self.stream.is_none() {
            let path = socket_path();
            match connect(&path, pid, on_input) {
                Ok(stream) => {
                    self.stream = Some(stream);
                    self.warned = false;
                    // The policy goes first, before any window message can activate the app.
                    let policy = app_policy();
                    tracing::info!(policy, "app activation policy");
                    let mut hello = message;
                    hello.op = OP_APP_POLICY;
                    hello.wid = 0;
                    hello.arg0 = policy;
                    if let Some(stream) = &mut self.stream {
                        let _ = stream.write_all(&hello.to_bytes());
                    }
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
        if let Some(stream) = &mut self.stream
            && stream.write_all(&message.to_bytes()).is_err()
        {
            let _ = stream.shutdown(Shutdown::Both);
            self.stream = None;
        }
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
    on_input: impl FnMut(AquaIpcMsg) + Send + 'static,
) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(path)?;
    let reader = stream.try_clone()?;
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    thread::Builder::new()
        .name("a4d-sky-ipc".into())
        .spawn(move || {
            tracing::dispatcher::with_default(&dispatch, || read_input(reader, pid, on_input));
        })?;
    Ok(stream)
}

fn read_input(mut reader: impl Read, pid: u32, mut on_input: impl FnMut(AquaIpcMsg)) {
    let mut frame = [0; FRAME_LEN];
    while reader.read_exact(&mut frame).is_ok() {
        let message = AquaIpcMsg::from_bytes(&frame);
        if message.magic == AQUA_MAGIC
            && message.pid == pid
            && ((OP_POINTER_MOTION..=OP_KEYBOARD_LAYOUT).contains(&message.op)
                || message.op == a4d_base::OP_STATUS_FRAME)
        {
            on_input(message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        read_input(Fragmented(&frames), 2, |msg| received.push(msg));
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].x, -5);
    }
}

pub const fn main_connection_id() -> u32 {
    0x10001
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
