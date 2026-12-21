//! The presenter connection: a socket to the compositor that says which process it presents for, and carries `Flush`.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use sugarplum_models::{DisplayConfig, Pid, Seq, WindowId, paths};
use sugarplum_protocol::{
    ClientMessage, Connected, Encode, FRAME_LEN, FrameDecoder, Header, ServerMessage,
};

/// What the compositor has said on the connection.
#[derive(Default)]
struct Said {
    display: Option<DisplayConfig>,
    /// The latest accepted frame of each window: its buffer generation and frame counter.
    accepted: HashMap<WindowId, (u32, u32)>,
}

/// A presenter connection.
pub struct Link {
    stream: UnixStream,
    pid: Pid,
    said: Arc<Mutex<Said>>,
}

impl Link {
    /// Connect and say that this process is presenting for itself; the compositor answers with the session's display and
    /// then acknowledges each frame it takes.
    pub fn open() -> io::Result<Self> {
        let path = paths::layer_readback_socket().into_path_buf();
        let stream = UnixStream::connect(path)?;
        stream.set_write_timeout(Some(std::time::Duration::from_secs(2)))?;
        let said = Arc::new(Mutex::new(Said::default()));
        let mut reader = stream.try_clone()?;
        let shared = Arc::clone(&said);
        thread::Builder::new()
            .name("sugarplum-readback-reader".into())
            .spawn(move || {
                let mut decoder = FrameDecoder::default();
                let mut chunk = [0; 4096];
                while let Ok(count) = reader.read(&mut chunk) {
                    if count == 0 {
                        return;
                    }
                    decoder.push(&chunk[..count]);
                    while let Ok(Some(packet)) = decoder.next_packet::<ServerMessage>() {
                        let mut said = shared.lock().unwrap_or_else(PoisonError::into_inner);
                        match packet.message {
                            Ok(ServerMessage::Reply(reply)) => {
                                if let Some(Connected { display, .. }) = reply.body() {
                                    said.display = Some(display);
                                }
                            }
                            Ok(ServerMessage::FrameAccepted {
                                wid,
                                generation,
                                frame,
                            }) => {
                                said.accepted.insert(wid, (generation, frame));
                            }
                            _ => {}
                        }
                    }
                }
            })?;
        let mut link = Self {
            stream,
            pid: Pid::current(),
            said,
        };
        link.send_numbered(&ClientMessage::Present, Seq(1))?;
        Ok(link)
    }

    /// The session's display, once the compositor has said it.
    pub fn display(&self) -> Option<DisplayConfig> {
        self.said
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .display
    }

    /// Whether the compositor has taken the frame `frame` of buffer generation `generation` of `wid`, or a later one.
    pub fn accepted(&self, wid: WindowId, generation: u32, frame: u32) -> bool {
        self.said
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .accepted
            .get(&wid)
            .is_some_and(|&(accepted_generation, accepted_frame)| {
                accepted_generation == generation && accepted_frame >= frame
            })
    }

    fn send_numbered(&mut self, message: &ClientMessage, seq: Seq) -> io::Result<()> {
        let frame = message.encode(Header { pid: self.pid, seq });
        self.stream.write_all(&<[u8; FRAME_LEN]>::from(frame))
    }

    /// Send one message.
    pub fn send(&mut self, message: &ClientMessage) -> io::Result<()> {
        self.send_numbered(message, Seq::default())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::os::unix::net::UnixListener;
    use std::time::{Duration, Instant};

    use euclid::Size2D;
    use sugarplum_models::{ConnectionId, PixelScale, PixelSize};
    use sugarplum_protocol::{Decode, Frame, Reply};

    use super::*;
    use crate::present::{Sent, plan};

    fn frame(bytes: &[u8]) -> Frame {
        zerocopy::FromBytes::read_from_bytes(bytes).unwrap()
    }

    fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
        for _ in 0..200 {
            if condition() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn a_frame_waits_for_the_display_is_sized_by_its_scale_and_is_resent_until_it_is_acknowledged()
    {
        let dir =
            std::env::temp_dir().join(format!("sugarplum-readback-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("windowserver.sock");
        let listener = UnixListener::bind(&path).unwrap();
        // SAFETY: this test is the only one that touches the variable.
        unsafe { std::env::set_var("SUGARPLUM_LAYER_READBACK_SOCK", &path) };
        let mut link = Link::open().unwrap();
        let (mut compositor, _) = listener.accept().unwrap();
        let mut bytes = [0; FRAME_LEN];
        compositor.read_exact(&mut bytes).unwrap();
        // The hello is `Present`, numbered, so that the compositor can answer it.
        let hello = frame(&bytes);
        assert_eq!(ClientMessage::decode(&hello), Ok(ClientMessage::Present));
        assert_eq!(hello.header().seq, Seq(1));
        assert_eq!(hello.header().pid, Pid::current());

        // Before the display reply there is no plan, so no frame can be made.
        assert_eq!(link.display(), None);
        assert_eq!(
            plan(
                link.display(),
                Size2D::new(232.0, 321.0),
                PixelScale::new(1.0)
            ),
            None
        );

        // The compositor says its display, whose scale is 2; the buffer follows the scale the compositor will expect.
        let display = DisplayConfig {
            width: 1280,
            height: 800,
            refresh_hz: 60,
            scale: 2,
        };
        let connected = Connected {
            connection: ConnectionId(65539),
            display,
        };
        let reply = ServerMessage::Reply(Reply::new(Seq(1), &connected));
        compositor
            .write_all(&<[u8; FRAME_LEN]>::from(reply.encode(Header {
                pid: Pid::current(),
                seq: Seq(1),
            })))
            .unwrap();
        assert!(wait_for(|| link.display().is_some()));
        let planned = plan(
            link.display(),
            Size2D::new(232.0, 321.0),
            PixelScale::new(1.0),
        )
        .unwrap();
        assert_eq!(planned.scale.get(), 2.0);
        assert_eq!(planned.pixels, PixelSize::new(464, 642));
        // A layer that already says 2 gets the same buffer, and nothing without a size gets one.
        assert_eq!(
            plan(
                link.display(),
                Size2D::new(232.0, 321.0),
                PixelScale::new(2.0)
            ),
            Some(planned)
        );
        assert_eq!(
            plan(
                link.display(),
                Size2D::new(0.0, 321.0),
                PixelScale::new(1.0)
            ),
            None
        );

        // The frame goes out; until the compositor acknowledges it, it is due again after 250 ms and not before.
        let t0 = Instant::now();
        let sent = Sent {
            wid: WindowId(100),
            size: planned.pixels,
            stride: 464 * 4,
            generation: 1,
            frame: 1,
            at: t0,
        };
        link.send(&sent.message()).unwrap();
        compositor.read_exact(&mut bytes).unwrap();
        assert_eq!(ClientMessage::decode(&frame(&bytes)), Ok(sent.message()));
        assert!(!sent.due(&link, t0 + Duration::from_millis(100)));
        assert!(sent.due(&link, t0 + Duration::from_millis(300)));
        // An acknowledgement of an older frame, or of another generation, does not count.
        let accept = |generation, frame| ServerMessage::FrameAccepted {
            wid: WindowId(100),
            generation,
            frame,
        };
        let write = |compositor: &mut std::os::unix::net::UnixStream, message: ServerMessage| {
            compositor
                .write_all(&<[u8; FRAME_LEN]>::from(message.encode(Header {
                    pid: Pid::current(),
                    seq: Seq::default(),
                })))
                .unwrap();
        };
        write(&mut compositor, accept(0, 1));
        write(&mut compositor, accept(1, 0));
        std::thread::sleep(Duration::from_millis(100));
        assert!(sent.due(&link, t0 + Duration::from_millis(300)));
        // The matching acknowledgement stops the resending.
        write(&mut compositor, accept(1, 1));
        assert!(wait_for(|| link.accepted(WindowId(100), 1, 1)));
        assert!(!sent.due(&link, t0 + Duration::from_secs(5)));
        // A newer frame of the same buffer is due until it is acknowledged in turn.
        let next = Sent {
            frame: 2,
            at: t0,
            ..sent
        };
        assert!(next.due(&link, t0 + Duration::from_millis(300)));
        let _ = std::fs::remove_dir_all(dir);
    }
}
