//! The presenter connection: a socket to the compositor that says which process it presents for, and carries `Flush`.
//!
//! The app's main thread never touches the socket. [`Presenter::submit`] and the other methods the tick calls only lock
//! short critical sections. One **writer thread** ([`Presenter::run`]) owns the connection: it connects, sends the
//! hello (`Present`), then the queued frames once the compositor has said its display, and reconnects when the link
//! goes. Each connection has one **reader thread** that takes what the compositor says. It waits on the socket and on a
//! pipe; dropping a connection closes the pipe's other end, which ends that thread, and waits for it.

use std::io::{self, PipeReader, PipeWriter, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustc_hash::FxHashMap;
use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::Errno;
use sugarplum_ipc::{ClientMessage, DecodeError, MessageDecoder, ServerMessage, encode};
use sugarplum_models::{BufferGeneration, DisplayConfig, FrameNumber, Pid, WindowId};
use sugarplum_sys::darwin;

use crate::outbox::Outbox;
use crate::present::Sent;

/// The least time between two attempts to connect to the compositor.
pub const RECONNECT_INTERVAL: Duration = Duration::from_millis(250);

/// How long a write to the compositor may stall before the connection is given up and made again.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

/// What the compositor has said on the connection, and what waits to be sent.
#[derive(Default)]
struct Inner {
    outbox: Outbox,
    display: Option<DisplayConfig>,
    /// The latest accepted frame of each window: its buffer generation and frame counter.
    accepted: FxHashMap<WindowId, (BufferGeneration, FrameNumber)>,
    /// Windows the compositor has said are gone, until the tick takes them.
    gone: Vec<WindowId>,
    /// The reader saw the connection end, or the compositor refused the hello.
    link_lost: bool,
    /// Why the reader could not read any further, if that is what ended the connection.
    unreadable: Option<DecodeError>,
    /// The compositor refused the hello, for example while it still holds this process's previous presenter: the link
    /// is given up and made again after [`RECONNECT_INTERVAL`].
    refused: bool,
    stop: bool,
}

/// The presenter: the shared state the tick and the connection threads meet in.
pub struct Presenter {
    path: PathBuf,
    pid: Pid,
    inner: Mutex<Inner>,
    wake: Condvar,
    started: AtomicBool,
    readers: AtomicUsize,
}

/// One connection: the socket the writer thread writes to, and the reader thread that goes with it.
///
/// Closing `open`, the write end of a pipe the reader waits on, ends the reader. Shutting the socket down would not do:
/// on macOS a `shutdown` that lands just as the reader starts a `read` sometimes never wakes it
/// (`docs/internals/unix-sockets.md`). The socket itself closes, and the compositor sees the end, once the reader is
/// joined and `stream` is dropped.
struct Link {
    stream: UnixStream,
    open: Option<PipeWriter>,
    reader: Option<JoinHandle<()>>,
}

impl Drop for Link {
    fn drop(&mut self) {
        // Closed before the join, which it lets return, so that nothing outlives the connection.
        drop(self.open.take());
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// Counts a reader thread while it lives.
struct Alive<'a>(&'a AtomicUsize);

impl Drop for Alive<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Presenter {
    /// A presenter for the compositor socket at `path`, speaking for this process. It does nothing until
    /// [`Presenter::run`] runs on a thread; [`Presenter::ensure_running`] starts that thread.
    #[must_use]
    pub fn new(path: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            path,
            pid: Pid::current(),
            inner: Mutex::new(Inner::default()),
            wake: Condvar::new(),
            started: AtomicBool::new(false),
            readers: AtomicUsize::new(0),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Start the writer thread, once. The thread is started from a dispatch queue of its own, never on the calling
    /// thread, which is the app's main thread; `dispatch` is the log the thread writes to.
    pub fn ensure_running(self: &Arc<Self>, dispatch: tracing::Dispatch) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let presenter = Arc::clone(self);
        darwin::background(move || {
            let writer = Arc::clone(&presenter);
            let scope = dispatch.clone();
            let spawned = thread::Builder::new()
                .name("sugarplum-readback-writer".into())
                .spawn(move || {
                    tracing::dispatcher::with_default(&dispatch, || writer.run());
                });
            if let Err(error) = spawned {
                presenter.started.store(false, Ordering::SeqCst);
                tracing::dispatcher::with_default(&scope, || {
                    tracing::warn!(%error, "cannot start the presenter's writer thread");
                });
            }
        });
    }

    /// Queue `frame` for the compositor, replacing the window's unsent older frame. Never blocks.
    pub fn submit(&self, frame: Sent) {
        self.lock().outbox.push(frame);
        self.wake.notify_all();
    }

    /// The session's display, once the compositor has said it on the current connection.
    pub fn display(&self) -> Option<DisplayConfig> {
        self.lock().display
    }

    /// Whether the compositor has taken the frame `frame` of buffer generation `generation` of `wid`, or a later one of
    /// that same generation. An acknowledgement of any other generation never counts.
    pub fn is_accepted(
        &self,
        wid: WindowId,
        generation: BufferGeneration,
        frame: FrameNumber,
    ) -> bool {
        self.lock()
            .accepted
            .get(&wid)
            .is_some_and(|&(accepted_generation, accepted_frame)| {
                accepted_generation == generation && accepted_frame >= frame
            })
    }

    /// The windows the compositor has said are gone since the last call.
    pub fn take_gone(&self) -> Vec<WindowId> {
        std::mem::take(&mut self.lock().gone)
    }

    /// Ask the writer thread to end, which it does within a write timeout.
    pub fn stop(&self) {
        self.lock().stop = true;
        self.wake.notify_all();
    }

    /// How many reader threads are running.
    pub fn live_readers(&self) -> usize {
        self.readers.load(Ordering::SeqCst)
    }

    /// The writer thread's body: keep a connection to the compositor, and send what is queued on it, until
    /// [`Presenter::stop`].
    pub fn run(self: &Arc<Self>) {
        // Whether the log has already said that there is no connection; it says so once (when the compositor is missing
        // or the link is lost), then logs at `debug` for each attempt until a connection is made.
        let mut reported = false;
        // Whether the log has already said that the compositor refuses the presenter, which it says once until a link is
        // accepted.
        let mut refusal_reported = false;
        loop {
            let attempt = Instant::now();
            match self.connect() {
                Ok(link) => {
                    tracing::debug!(path = %self.path.display(), "presenter socket open");
                    self.serve(&link);
                    drop(link);
                    let (accepted, refused, unreadable) = {
                        let mut inner = self.lock();
                        if inner.stop {
                            return;
                        }
                        let unreadable = inner.unreadable.take();
                        (inner.display.is_some(), inner.refused, unreadable)
                    };
                    reported = true;
                    if accepted {
                        refusal_reported = false;
                    }
                    if !refused {
                        let error = unreadable.map(tracing::field::display);
                        tracing::warn!(error, "presenter connection lost");
                    } else if refusal_reported {
                        tracing::debug!("the compositor refused the presenter");
                    } else {
                        refusal_reported = true;
                        tracing::warn!("the compositor refused the presenter; retrying");
                    }
                }
                Err(error) if reported => {
                    tracing::debug!(%error, "no presenter connection to the compositor");
                }
                Err(error) => {
                    reported = true;
                    tracing::warn!(%error, "no presenter connection to the compositor");
                }
            }
            // At most one attempt per interval, counted from the start of the last one.
            let mut inner = self.lock();
            while !inner.stop {
                let Some(left) = RECONNECT_INTERVAL.checked_sub(attempt.elapsed()) else {
                    break;
                };
                inner = self
                    .wake
                    .wait_timeout(inner, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            if inner.stop {
                return;
            }
        }
    }

    /// Connect, say hello, and start the reader thread.
    fn connect(self: &Arc<Self>) -> io::Result<Link> {
        let stream = UnixStream::connect(&self.path)?;
        // A failed option is not fatal: the write error that follows a closed peer is handled either way, and only the
        // signal it could raise is lost.
        if let Err(error) = darwin::set_no_sigpipe(stream.as_fd()) {
            tracing::debug!(%error, "SO_NOSIGPIPE refused");
        }
        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        {
            // What the old connection said is not true of the new one.
            let mut inner = self.lock();
            inner.display = None;
            inner.accepted.clear();
            inner.link_lost = false;
            inner.unreadable = None;
            inner.refused = false;
        }
        let reading = stream.try_clone()?;
        let (closed, open) = io::pipe()?;
        // Counted before the thread exists, so that a reader is never alive without being counted.
        self.readers.fetch_add(1, Ordering::SeqCst);
        let presenter = Arc::clone(self);
        let dispatch = tracing::dispatcher::get_default(Clone::clone);
        let reader = thread::Builder::new()
            .name("sugarplum-readback-reader".into())
            .spawn(move || {
                let _alive = Alive(&presenter.readers);
                tracing::dispatcher::with_default(&dispatch, || presenter.read(reading, &closed));
            })
            .inspect_err(|_| {
                self.readers.fetch_sub(1, Ordering::SeqCst);
            })?;
        // From here on every return drops the link, which ends the reader.
        let link = Link {
            stream,
            open: Some(open),
            reader: Some(reader),
        };
        // The compositor answers with the display.
        write(
            &link.stream,
            &ClientMessage::Present { pid: self.pid },
            &mut Vec::new(),
        )?;
        Ok(link)
    }

    /// Send the queued frames, once the display is known, until the link breaks or the presenter is stopped.
    fn serve(&self, link: &Link) {
        // Kept, so that a frame costs no allocation.
        let mut bytes = Vec::new();
        loop {
            let frames = {
                let mut inner = self.lock();
                loop {
                    if inner.stop || inner.link_lost {
                        return;
                    }
                    // No frame before the compositor has said its display: a window's backing size depends on it, and a
                    // frame of any other size is refused.
                    if inner.display.is_some() && !inner.outbox.is_empty() {
                        break inner.outbox.drain();
                    }
                    inner = self
                        .wake
                        .wait(inner)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            for sent in frames {
                if let Err(error) = write(&link.stream, &sent.message(), &mut bytes) {
                    tracing::debug!(%error, "presenter write failed");
                    return;
                }
                tracing::debug!(
                    wid = sent.wid.0,
                    width = sent.size.width,
                    height = sent.size.height,
                    generation = sent.generation.0,
                    frame = sent.frame.0,
                    "frame presented"
                );
            }
        }
    }

    /// The reader thread's body: take what the compositor says until the connection ends or the writer thread drops the
    /// link, which closes the other end of `closed`.
    fn read(&self, mut stream: UnixStream, closed: &PipeReader) {
        let mut decoder = MessageDecoder::default();
        let mut chunk = [0; 4096];
        'connection: loop {
            // The wait is here and never in the read, which the drop of the link could not end.
            let mut waiting = [
                PollFd::new(closed, PollFlags::IN),
                PollFd::new(&stream, PollFlags::IN),
            ];
            match poll(&mut waiting, None) {
                Ok(_) => {}
                Err(Errno::INTR) => continue,
                Err(_) => break,
            }
            let [dropped, readable] = waiting.map(|descriptor| !descriptor.revents().is_empty());
            if dropped {
                break;
            }
            if !readable {
                continue;
            }
            let count = match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            decoder.push(&chunk[..count]);
            loop {
                match decoder.next_message() {
                    Ok(Some(message)) => self.take(message),
                    Ok(None) => break,
                    Err(error) => {
                        self.lock().unreadable = Some(error);
                        break 'connection;
                    }
                }
            }
        }
        self.lock().link_lost = true;
        self.wake.notify_all();
    }

    /// What one message from the compositor changes.
    fn take(&self, message: ServerMessage) {
        let mut inner = self.lock();
        match message {
            // One of these two answers the hello.
            ServerMessage::PresenterAttached { display } => {
                tracing::info!(path = %self.path.display(), "presenter connected");
                inner.display = Some(display);
            }
            ServerMessage::PresenterRefused => {
                inner.refused = true;
                inner.link_lost = true;
            }
            ServerMessage::FrameAccepted {
                wid,
                generation,
                frame,
            } => {
                // A later acknowledgement never lowers an earlier one.
                let accepted = inner.accepted.entry(wid).or_insert((generation, frame));
                *accepted = (*accepted).max((generation, frame));
            }
            ServerMessage::WindowGone { wid } => {
                inner.accepted.remove(&wid);
                inner.outbox.remove(wid);
                inner.gone.push(wid);
            }
            _ => return,
        }
        drop(inner);
        self.wake.notify_all();
    }
}

/// Write a message whole. `bytes` is where it is encoded; what it held before is dropped.
fn write(mut stream: &UnixStream, message: &ClientMessage, bytes: &mut Vec<u8>) -> io::Result<()> {
    bytes.clear();
    encode(message, bytes);
    stream.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::FileTypeExt;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc;

    use euclid::Size2D;
    use sugarplum_models::{
        ConnectionId, DesktopSize, DisplayScale, PixelScale, PixelSize, RefreshRate, Stride,
    };
    use tracing::field::{Field, Visit};

    use super::*;
    use crate::present::plan;
    use crate::table::{Drawn, Table};

    /// The tests open sockets and count them, so they take turns.
    static TAKE_TURNS: Mutex<()> = Mutex::new(());

    fn turn() -> MutexGuard<'static, ()> {
        TAKE_TURNS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A compositor stand-in: a listener on a socket in a directory of its own.
    struct Fake {
        dir: PathBuf,
        listener: UnixListener,
    }

    impl Fake {
        fn new() -> Self {
            static NUMBER: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "sugarplum-presenter-{}-{}",
                std::process::id(),
                NUMBER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            let listener = UnixListener::bind(dir.join("windowserver.sock")).unwrap();
            listener.set_nonblocking(true).unwrap();
            Self { dir, listener }
        }

        fn path(&self) -> PathBuf {
            self.dir.join("windowserver.sock")
        }

        /// The next connection, waiting up to three seconds for it.
        fn accept(&self) -> UnixStream {
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                match self.listener.accept() {
                    Ok((stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        stream
                            .set_read_timeout(Some(Duration::from_secs(3)))
                            .unwrap();
                        return stream;
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "the presenter did not connect");
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            }
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    /// A presenter whose writer thread runs, stopped and joined when this is dropped (also when a test fails).
    struct Running {
        presenter: Arc<Presenter>,
        writer: Option<JoinHandle<()>>,
    }

    impl Running {
        fn new(path: PathBuf) -> Self {
            Self::with_log(path, &tracing::Dispatch::none())
        }

        fn with_log(path: PathBuf, dispatch: &tracing::Dispatch) -> Self {
            let presenter = Presenter::new(path);
            let writer = Arc::clone(&presenter);
            let dispatch = dispatch.clone();
            let writer = thread::spawn(move || {
                tracing::dispatcher::with_default(&dispatch, || writer.run());
            });
            Self {
                presenter,
                writer: Some(writer),
            }
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.presenter.stop();
            if let Some(writer) = self.writer.take() {
                let _ = writer.join();
            }
        }
    }

    /// The next message, and not a byte more, so that the one after it is still in the stream.
    fn read_message(stream: &mut UnixStream) -> io::Result<ClientMessage> {
        let mut decoder = MessageDecoder::default();
        let mut length = [0; 4];
        stream.read_exact(&mut length)?;
        let mut body = vec![0; u32::from_le_bytes(length) as usize];
        stream.read_exact(&mut body)?;
        decoder.push(&length);
        decoder.push(&body);
        Ok(decoder.next_message().unwrap().unwrap())
    }

    fn hello() -> ClientMessage {
        ClientMessage::Present {
            pid: Pid::current(),
        }
    }

    fn say(stream: &mut UnixStream, message: &ServerMessage) {
        let mut bytes = Vec::new();
        encode(message, &mut bytes);
        stream.write_all(&bytes).unwrap();
    }

    fn display(scale: u32) -> DisplayConfig {
        DisplayConfig {
            size: DesktopSize::new(1280, 800),
            refresh: RefreshRate(60),
            scale: DisplayScale::new(scale),
        }
    }

    fn say_display(stream: &mut UnixStream, scale: u32) {
        let attached = ServerMessage::PresenterAttached {
            display: display(scale),
        };
        say(stream, &attached);
    }

    fn sent(wid: u32, generation: u32, frame: u32) -> Sent {
        Sent {
            wid: WindowId(wid),
            size: PixelSize::new(464, 642),
            stride: Stride(464 * 4),
            generation: BufferGeneration(generation),
            frame: FrameNumber(frame),
            at: Instant::now(),
        }
    }

    fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
        for _ in 0..400 {
            if condition() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// How many sockets this process has open.
    fn open_sockets() -> usize {
        // While other processes use `/dev/fd` too, macOS sometimes says that an open descriptor is not one, and the
        // next few tries say what it is. A descriptor closed since the listing fails every try and is not counted.
        const TRIES: u32 = 100;
        fs::read_dir("/dev/fd")
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                (0..TRIES)
                    .find_map(|_| fs::metadata(path).ok())
                    .is_some_and(|meta| meta.file_type().is_socket())
            })
            .count()
    }

    #[test]
    fn the_hello_names_the_process_and_no_frame_goes_out_before_the_display_reply() {
        let _turn = turn();
        let fake = Fake::new();
        let running = Running::new(fake.path());
        let mut compositor = fake.accept();
        assert_eq!(read_message(&mut compositor).unwrap(), hello());

        // Before the display reply there is no plan, and a frame handed over anyway stays queued.
        assert_eq!(running.presenter.display(), None);
        assert_eq!(
            plan(
                running.presenter.display(),
                Size2D::new(232.0, 321.0),
                PixelScale::new(1.0)
            ),
            None
        );
        running.presenter.submit(sent(100, 1, 1));
        compositor
            .set_read_timeout(Some(Duration::from_millis(400)))
            .unwrap();
        let early = read_message(&mut compositor);
        assert!(
            early.is_err_and(|error| matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            )),
            "a Flush was sent before the display reply"
        );

        // The compositor says its display, whose scale is 2: the buffer follows the scale the compositor will expect, and
        // the queued frame goes out.
        say_display(&mut compositor, 2);
        assert!(wait_for(|| running.presenter.display().is_some()));
        let planned = plan(
            running.presenter.display(),
            Size2D::new(232.0, 321.0),
            PixelScale::new(1.0),
        )
        .unwrap();
        assert_eq!(planned.pixels, PixelSize::new(464, 642));
        compositor
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let flush = read_message(&mut compositor).unwrap();
        assert_eq!(flush, sent(100, 1, 1).message());
    }

    #[test]
    fn an_acknowledgement_only_counts_for_its_own_generation_and_never_lowers_an_earlier_one() {
        let presenter = Presenter::new(PathBuf::from("/nonexistent"));
        let ack = |generation, frame| ServerMessage::FrameAccepted {
            wid: WindowId(100),
            generation: BufferGeneration(generation),
            frame: FrameNumber(frame),
        };
        let is_accepted = |wid, generation, frame| {
            presenter.is_accepted(
                WindowId(wid),
                BufferGeneration(generation),
                FrameNumber(frame),
            )
        };
        assert!(!is_accepted(100, 1, 1));
        presenter.take(ack(1, 3));
        // The frame itself and earlier ones of the buffer count; later ones do not.
        assert!(is_accepted(100, 1, 3));
        assert!(is_accepted(100, 1, 1));
        assert!(!is_accepted(100, 1, 4));
        // A new buffer's frames are not satisfied by the old buffer's acknowledgement, whatever its frame number.
        assert!(!is_accepted(100, 2, 0));
        assert!(!is_accepted(100, 2, 3));
        presenter.take(ack(2, 4));
        assert!(is_accepted(100, 2, 4));
        assert!(!is_accepted(100, 1, 3));
        // A late acknowledgement of the old buffer changes nothing.
        presenter.take(ack(1, 99));
        assert!(is_accepted(100, 2, 4));
        assert!(!is_accepted(100, 1, 99));
        // Another window has its own.
        assert!(!is_accepted(101, 2, 4));
    }

    #[test]
    fn window_gone_drops_the_queued_frame_the_acknowledgements_and_the_entry_and_nothing_is_resent()
    {
        let _turn = turn();
        let fake = Fake::new();
        let running = Running::new(fake.path());
        let mut compositor = fake.accept();
        read_message(&mut compositor).unwrap();
        // Window 5's frame is queued (the display is not known yet), and the table holds the window with a frame sent.
        let t0 = Instant::now();
        let mut table: Table<&str, u8> = Table::default();
        table.set(ConnectionId(5), WindowId(5), "context", t0);
        let drawn = Drawn {
            new_buffer: Some(1),
            changed: true,
            size: PixelSize::new(464, 642),
            stride: Stride(464 * 4),
        };
        let frame = table
            .record(WindowId(5), drawn, t0, |_| false)
            .expect("a frame");
        running.presenter.submit(frame);
        running.presenter.submit(sent(6, 1, 1));
        // The compositor takes an earlier frame of window 5, then says the window is gone, and then its display.
        say(
            &mut compositor,
            &ServerMessage::FrameAccepted {
                wid: WindowId(5),
                generation: BufferGeneration(1),
                frame: FrameNumber(1),
            },
        );
        say(
            &mut compositor,
            &ServerMessage::WindowGone { wid: WindowId(5) },
        );
        say_display(&mut compositor, 1);
        // Only window 6's frame goes out; window 5's was dropped from the queue.
        let flush = read_message(&mut compositor).unwrap();
        assert_eq!(flush, sent(6, 1, 1).message());
        compositor
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        assert!(read_message(&mut compositor).is_err(), "window 5 was sent");
        assert!(
            !running
                .presenter
                .is_accepted(WindowId(5), BufferGeneration(1), FrameNumber(1))
        );
        // What the tick does with it: take the gone windows, and the table drops the window and its context.
        let gone = running.presenter.take_gone();
        assert_eq!(gone, [WindowId(5)]);
        assert!(running.presenter.take_gone().is_empty());
        let begin = table.begin_tick(&gone);
        assert_eq!(begin.removed, ["context"]);
        assert!(begin.work.is_empty());
        assert!(!table.ticking(), "the tick stops with the last window");
        // No resend: the window is not in the table any more to be due.
        assert!(
            table
                .record(
                    WindowId(5),
                    Drawn {
                        new_buffer: None,
                        changed: false,
                        size: PixelSize::new(1, 1),
                        stride: Stride(4)
                    },
                    t0 + Duration::from_secs(5),
                    |_| false
                )
                .is_none()
        );
    }

    #[test]
    fn a_link_that_dies_is_made_again_without_leaking_a_thread_or_a_socket() {
        let _turn = turn();
        let fake = Fake::new();
        let running = Running::new(fake.path());
        let mut first = fake.accept();
        read_message(&mut first).unwrap();
        say_display(&mut first, 2);
        assert!(wait_for(|| running.presenter.display().is_some()));
        assert_eq!(running.presenter.live_readers(), 1);
        let baseline = open_sockets();
        let mut compositor = first;
        let mut previous = Instant::now();
        for round in 0..5 {
            // The compositor drops the connection: the reader sees the end, the writer gives the link up (which waits for
            // the reader), and it connects again, not sooner than the reconnect interval after its last attempt.
            drop(compositor);
            compositor = fake.accept();
            assert_eq!(read_message(&mut compositor).unwrap(), hello());
            let waited = previous.elapsed();
            assert!(
                waited >= RECONNECT_INTERVAL - Duration::from_millis(60),
                "round {round}: reconnected after {waited:?}"
            );
            previous = Instant::now();
            // What the old link said is forgotten: the new one has to say the display itself.
            assert_eq!(running.presenter.display(), None, "round {round}");
            assert_eq!(
                running.presenter.live_readers(),
                1,
                "round {round}: a reader thread outlived its link"
            );
            assert_eq!(
                open_sockets(),
                baseline,
                "round {round}: a socket was left open"
            );
            say_display(&mut compositor, 2);
            assert!(wait_for(|| running.presenter.display().is_some()));
        }
        // The new link carries frames.
        running.presenter.submit(sent(100, 1, 1));
        let flush = read_message(&mut compositor).unwrap();
        assert_eq!(flush, sent(100, 1, 1).message());
        let presenter = Arc::clone(&running.presenter);
        drop(running);
        assert_eq!(
            presenter.live_readers(),
            0,
            "a reader thread was left behind"
        );
        drop(compositor);
    }

    #[test]
    fn a_refused_hello_gives_the_link_up_and_the_presenter_tries_again() {
        let _turn = turn();
        let fake = Fake::new();
        let running = Running::new(fake.path());
        // The compositor still holds this process's previous presenter and refuses the hello, keeping the socket open.
        let mut refused = fake.accept();
        assert_eq!(read_message(&mut refused).unwrap(), hello());
        say(&mut refused, &ServerMessage::PresenterRefused);
        // The presenter gives that link up by itself and says hello again on a new one, which is accepted.
        let started = Instant::now();
        let mut compositor = fake.accept();
        assert!(
            started.elapsed() < RECONNECT_INTERVAL * 4,
            "the presenter did not try again"
        );
        assert_eq!(read_message(&mut compositor).unwrap(), hello());
        let mut end = [0; 1];
        assert_eq!(
            refused.read(&mut end).unwrap(),
            0,
            "the refused link is still open"
        );
        assert_eq!(running.presenter.display(), None);
        say_display(&mut compositor, 2);
        assert!(wait_for(|| running.presenter.display().is_some()));
        running.presenter.submit(sent(100, 1, 1));
        let flush = read_message(&mut compositor).unwrap();
        assert_eq!(flush, sent(100, 1, 1).message());
        let presenter = Arc::clone(&running.presenter);
        drop(running);
        assert_eq!(
            presenter.live_readers(),
            0,
            "a reader thread was left behind"
        );
        drop(compositor);
    }

    #[test]
    fn a_missing_compositor_never_blocks_the_caller_and_the_presenter_connects_when_it_appears() {
        let _turn = turn();
        let dir =
            std::env::temp_dir().join(format!("sugarplum-presenter-late-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("windowserver.sock");
        let running = Running::new(path.clone());
        // Every call the tick makes returns at once, however often and with nobody to talk to.
        let started = Instant::now();
        for frame in 0..5_000 {
            running.presenter.submit(sent(frame % 100, 1, frame));
            let _ = running.presenter.display();
            let _ = running
                .presenter
                .is_accepted(WindowId(1), BufferGeneration(1), FrameNumber(1));
            let _ = running.presenter.take_gone();
        }
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "the calls took {:?}",
            started.elapsed()
        );
        // The socket appears later: the writer finds it within a reconnect interval or two.
        thread::sleep(RECONNECT_INTERVAL * 2);
        let listener = UnixListener::bind(&path).unwrap();
        let (mut compositor, _) = listener.accept().unwrap();
        compositor
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        assert_eq!(read_message(&mut compositor).unwrap(), hello());
        drop(running);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_compositor_that_stops_reading_never_blocks_the_caller() {
        let _turn = turn();
        let fake = Fake::new();
        let running = Running::new(fake.path());
        let mut compositor = fake.accept();
        read_message(&mut compositor).unwrap();
        say_display(&mut compositor, 1);
        assert!(wait_for(|| running.presenter.display().is_some()));
        // The compositor takes nothing more. 64 windows' frames at a time, enough rounds to fill the socket's buffers
        // several times over: the writer ends up stuck in a write, and the callers still return at once.
        let mut slowest = Duration::ZERO;
        for round in 0..200 {
            for wid in 0..64 {
                let started = Instant::now();
                running.presenter.submit(sent(wid, 1, round));
                slowest = slowest.max(started.elapsed());
            }
            thread::sleep(Duration::from_millis(1));
        }
        assert!(
            slowest < Duration::from_millis(100),
            "a submit took {slowest:?}"
        );
        // The writer is really stuck, which makes the check above worth something: its batch is in flight and the
        // queue behind it is full again.
        assert!(wait_for(|| running.presenter.lock().outbox.len() == 64));
        // Let it go: the compositor reads everything, so the writer is free to end.
        compositor.set_nonblocking(true).unwrap();
        let mut sink = [0; 4096];
        while !running.presenter.lock().outbox.is_empty() {
            let _ = compositor.read(&mut sink);
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_link_the_writer_gives_up_does_not_leave_its_reader_or_its_sockets_behind() {
        // The compositor stays connected but takes nothing: the writer's write times out, it gives the link up and
        // connects again. Before, the reader thread of the old link stayed blocked in its read for ever.
        let _turn = turn();
        let fake = Fake::new();
        let running = Running::new(fake.path());
        let mut stalled = fake.accept();
        read_message(&mut stalled).unwrap();
        say_display(&mut stalled, 1);
        assert!(wait_for(|| running.presenter.display().is_some()));
        assert_eq!(running.presenter.live_readers(), 1);
        let baseline = open_sockets();
        let started = Instant::now();
        let mut again = None;
        for round in 0.. {
            for wid in 0..64 {
                running.presenter.submit(sent(wid, 1, round));
            }
            thread::sleep(Duration::from_millis(2));
            // The writer is stuck for the write timeout; then the new connection is waiting to be accepted.
            if let Ok((stream, _)) = fake.listener.accept() {
                again = Some(stream);
                break;
            }
            assert!(
                started.elapsed() < WRITE_TIMEOUT * 3,
                "the writer never gave the link up"
            );
        }
        let mut again = again.unwrap();
        again.set_nonblocking(false).unwrap();
        again
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        assert_eq!(read_message(&mut again).unwrap(), hello());
        assert!(started.elapsed() >= WRITE_TIMEOUT - Duration::from_millis(100));
        assert_eq!(
            running.presenter.live_readers(),
            1,
            "the old link's reader is still running"
        );
        // The test still holds the first connection's compositor end; nothing of the presenter's old link is open.
        assert_eq!(
            open_sockets(),
            baseline + 1,
            "the old link's sockets were left open"
        );
        drop(stalled);
    }

    #[test]
    fn a_link_dropped_while_its_reader_starts_to_wait_always_ends_the_reader() {
        // The compositor keeps its end open, so only the drop can end the reader. Ending it by shutting the socket down
        // left the join waiting for ever about once in several hundred links on macOS, when the shutdown landed just as
        // the reader began its read: hence the number of links, and the delays spread over a reader's first moments.
        const LINKS: u32 = 12_000;
        const DELAY_STEPS: u32 = 64;
        const DELAY_STEP: Duration = Duration::from_nanos(500);
        const STUCK: Duration = Duration::from_secs(5);
        let _turn = turn();
        let (dropped, progress) = mpsc::channel();
        // On a thread of its own, so that a drop that never returns fails the test and does not hang it.
        let links = thread::spawn(move || {
            let fake = Fake::new();
            let presenter = Presenter::new(fake.path());
            for round in 0..LINKS {
                let link = presenter.connect().unwrap();
                let (_compositor, _) = fake.listener.accept().unwrap();
                let connected = Instant::now();
                while connected.elapsed() < DELAY_STEP * (round % DELAY_STEPS) {
                    std::hint::spin_loop();
                }
                drop(link);
                assert_eq!(presenter.live_readers(), 0, "link {round}");
                dropped.send(()).unwrap();
            }
        });
        for round in 0..LINKS {
            match progress.recv_timeout(STUCK) {
                Ok(()) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    panic!("dropping link {round} did not end its reader")
                }
                // The thread panicked, which the join says.
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        links.join().unwrap();
    }

    /// Collects the level and text of the events of one test, with the error an event has.
    struct Events(Arc<Mutex<Vec<(tracing::Level, String)>>>);

    struct Text(String);

    impl Visit for Text {
        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            match field.name() {
                "message" => self.0.insert_str(0, &format!("{value:?}")),
                "error" => self.0.push_str(&format!(" error={value:?}")),
                _ => {}
            }
        }
    }

    impl tracing::Subscriber for Events {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let mut text = Text(String::new());
            event.record(&mut text);
            self.0
                .lock()
                .unwrap()
                .push((*event.metadata().level(), text.0));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    #[test]
    fn a_missing_compositor_is_one_warning_and_then_debug_until_it_connects_again() {
        let _turn = turn();
        let events = Arc::new(Mutex::new(Vec::new()));
        let dispatch = tracing::Dispatch::new(Events(Arc::clone(&events)));
        let dir =
            std::env::temp_dir().join(format!("sugarplum-presenter-log-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("windowserver.sock");
        let running = Running::with_log(path.clone(), &dispatch);
        // About five attempts with nobody there.
        thread::sleep(RECONNECT_INTERVAL * 4 + Duration::from_millis(100));
        let count = |level: tracing::Level, needle: &str| {
            events
                .lock()
                .unwrap()
                .iter()
                .filter(|(seen, text)| *seen == level && text.contains(needle))
                .count()
        };
        assert_eq!(count(tracing::Level::WARN, "no presenter connection"), 1);
        assert!(
            count(tracing::Level::DEBUG, "no presenter connection") >= 3,
            "{:?}",
            events.lock().unwrap()
        );
        // The compositor comes, and goes: the loss is a warning of its own, and so is no more than one.
        let listener = UnixListener::bind(&path).unwrap();
        let (mut compositor, _) = listener.accept().unwrap();
        // Once the hello is read the link is up; the loss is then the reader's to see.
        compositor
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        read_message(&mut compositor).unwrap();
        drop(compositor);
        assert!(wait_for(
            || count(tracing::Level::WARN, "connection lost") == 1
        ));
        drop(listener);
        fs::remove_file(&path).unwrap();
        thread::sleep(RECONNECT_INTERVAL * 3);
        assert_eq!(count(tracing::Level::WARN, "connection lost"), 1);
        assert_eq!(count(tracing::Level::WARN, "no presenter connection"), 1);
        drop(running);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stream_that_cannot_be_read_is_given_up_with_one_warning_and_made_again() {
        let _turn = turn();
        let events = Arc::new(Mutex::new(Vec::new()));
        let dispatch = tracing::Dispatch::new(Events(Arc::clone(&events)));
        let fake = Fake::new();
        let running = Running::with_log(fake.path(), &dispatch);
        let mut compositor = fake.accept();
        read_message(&mut compositor).unwrap();
        say_display(&mut compositor, 1);
        // One byte, which is no message.
        compositor.write_all(&[1, 0, 0, 0, 0xff]).unwrap();
        let mut again = fake.accept();
        assert_eq!(read_message(&mut again).unwrap(), hello());
        assert_eq!(
            compositor.read(&mut [0]).unwrap(),
            0,
            "the unreadable link is still open"
        );
        drop(running);
        let events = events.lock().unwrap();
        let warnings: Vec<_> = events
            .iter()
            .filter(|(level, _)| *level == tracing::Level::WARN)
            .map(|(_, text)| &text[..])
            .collect();
        assert!(
            matches!(warnings[..], [lost] if lost.starts_with("presenter connection lost error=not a message")),
            "{warnings:?}"
        );
    }
}
