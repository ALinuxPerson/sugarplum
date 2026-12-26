//! The subcommands that ask a running server for something, for the harness: a screenshot, or the list of the windows. They
//! are part of this binary so that they always match the server they talk to.
//!
//! What a script reads is one line and the exit code: 0 when the file was saved, 1 when the server refused or failed, 2 for
//! wrong arguments, and 3 when the server cannot be reached or does not answer in time. The line is on stdout for the first
//! two and on stderr for the others.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use sugarplum_ipc::{ClientMessage, MessageDecoder, ServerMessage, encode};
use sugarplum_models::{ScreenshotError, ScreenshotFlags};
use sugarplum_windowserver_base::FileName;

/// What to ask a running server for.
#[derive(Debug, clap::Subcommand)]
pub enum Tool {
    /// Save the desktop to a PNG file.
    Screenshot {
        #[command(flatten)]
        target: Target,
        /// Draw the cursor too. Has no effect on --output.
        #[arg(long)]
        cursor: bool,
        /// Save what is scanned out, with its black bars, instead of the desktop (drm backend only).
        #[arg(long)]
        output: bool,
    },
    /// Save the list of every window, front to back, to a JSON file.
    WindowList {
        #[command(flatten)]
        target: Target,
    },
}

/// Which server to ask, and for which file.
#[derive(Debug, clap::Args)]
pub struct Target {
    /// The server's socket.
    socket: PathBuf,
    /// The file to write in the server's screenshot directory: up to 255 bytes of [A-Za-z0-9._-], with no leading dot, ending
    /// in .png for a screenshot and in .json for a window list.
    name: String,
    /// How many seconds to wait for the answer.
    #[arg(long, default_value = "10", value_parser = seconds)]
    timeout: Duration,
}

fn seconds(text: &str) -> Result<Duration, String> {
    let seconds: f64 = text.parse().map_err(|_| "not a number".to_owned())?;
    Duration::try_from_secs_f64(seconds).map_err(|error| error.to_string())
}

/// The exit codes, which the harness reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Exit {
    /// The file was saved.
    Saved = 0,
    /// The server refused, or could not save the file.
    Refused = 1,
    /// The arguments are wrong.
    Usage = 2,
    /// The server cannot be reached, or did not answer in time.
    NoAnswer = 3,
}

/// How a request ended, and the line to print.
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    exit: Exit,
    line: String,
}

impl Tool {
    /// Ask, print how it ended, and return the exit code.
    pub fn run(self) -> ExitCode {
        let Outcome { exit, line } = self.ask();
        match exit {
            Exit::Saved | Exit::Refused => println!("{line}"),
            Exit::Usage | Exit::NoAnswer => eprintln!("{line}"),
        }
        ExitCode::from(exit as u8)
    }

    fn ask(self) -> Outcome {
        let (what, extension, target, message) = match self {
            Self::Screenshot {
                target,
                cursor,
                output,
            } => {
                let mut flags = ScreenshotFlags::empty();
                flags.set(ScreenshotFlags::CURSOR, cursor);
                flags.set(ScreenshotFlags::OUTPUT, output);
                let name = target.name.clone();
                let message = ClientMessage::Screenshot { name, flags };
                ("screenshot", ".png", target, message)
            }
            Self::WindowList { target } => {
                let name = target.name.clone();
                let message = ClientMessage::WindowList { name };
                ("window list", ".json", target, message)
            }
        };
        let Some(name) = FileName::new(target.name.clone(), extension) else {
            return Outcome {
                exit: Exit::Usage,
                line: format!("{what}: invalid name"),
            };
        };
        match target.exchange(&message) {
            Ok(Ok(saved)) => Outcome {
                exit: Exit::Saved,
                line: format!("{what} ok {saved} name={name}"),
            },
            Ok(Err(error)) => Outcome {
                exit: Exit::Refused,
                line: format!(
                    "{what} failed code={} ({error}) name={name}",
                    i32::from(error)
                ),
            },
            Err(error) => Outcome {
                exit: Exit::NoAnswer,
                line: format!("{what} failed: {error}"),
            },
        }
    }
}

impl Target {
    /// Send the request and wait for its answer: what was saved, in words, or why nothing was.
    fn exchange(&self, message: &ClientMessage) -> io::Result<Result<String, ScreenshotError>> {
        let deadline = Instant::now() + self.timeout;
        let left = || {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                Err(io::Error::new(io::ErrorKind::TimedOut, "timeout"))
            } else {
                Ok(Some(left))
            }
        };
        let mut stream = UnixStream::connect(&self.socket)?;
        let mut bytes = Vec::new();
        encode(message, &mut bytes);
        stream.set_write_timeout(left()?)?;
        stream.write_all(&bytes)?;
        let mut decoder = MessageDecoder::default();
        let mut buffer = [0; 256];
        loop {
            stream.set_read_timeout(left()?)?;
            match stream.read(&mut buffer) {
                Ok(0) => return Err(io::Error::other("connection closed")),
                Ok(count) => decoder.push(&buffer[..count]),
                // A read that timed out finds no time left above.
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                    ) => {}
                Err(error) => return Err(error),
            }
            match decoder.next_message().map_err(io::Error::other)? {
                Some(ServerMessage::Screenshot(result)) => {
                    return Ok(result.map(|size| format!("{}x{}", size.width, size.height)));
                }
                Some(ServerMessage::WindowList(result)) => {
                    return Ok(result.map(|count| format!("{count} windows")));
                }
                Some(other) => {
                    return Err(io::Error::other(format!("unexpected answer {other:?}")));
                }
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::net::UnixListener;
    use std::thread;

    use sugarplum_models::PixelSize;

    use super::*;

    fn target(socket: &str, name: &str) -> Target {
        Target {
            socket: PathBuf::from(socket),
            name: name.into(),
            timeout: Duration::from_millis(200),
        }
    }

    fn window_list(socket: &str, name: &str) -> Tool {
        Tool::WindowList {
            target: target(socket, name),
        }
    }

    fn outcome(exit: Exit, line: &str) -> Outcome {
        Outcome {
            exit,
            line: line.into(),
        }
    }

    /// What `tool` makes of a server that answers its request with `answer` and closes, and the request.
    fn asked(tool: impl FnOnce(&str) -> Tool, answer: &[u8]) -> (Outcome, ClientMessage) {
        static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        // In `/tmp` whatever `TMPDIR` is: a socket's path is limited to about 100 bytes, and `TMPDIR` can be long.
        let path = PathBuf::from(format!(
            "/tmp/sugarplum-tools-test-{}-{}.sock",
            std::process::id(),
            NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let listener = UnixListener::bind(&path).unwrap();
        let tool = tool(path.to_str().unwrap());
        let result = thread::scope(|scope| {
            let server = scope.spawn(|| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut decoder = MessageDecoder::default();
                let mut buffer = [0; 1024];
                let request = loop {
                    if let Some(request) = decoder.next_message().unwrap() {
                        break request;
                    }
                    let count = stream.read(&mut buffer).unwrap();
                    assert_ne!(count, 0, "the tool closed the connection");
                    decoder.push(&buffer[..count]);
                };
                stream.write_all(answer).unwrap();
                request
            });
            (tool.ask(), server.join().unwrap())
        });
        fs::remove_file(&path).unwrap();
        result
    }

    fn encoded(message: &ServerMessage) -> Vec<u8> {
        let mut bytes = Vec::new();
        encode(message, &mut bytes);
        bytes
    }

    #[test]
    fn a_screenshot_is_asked_for_and_its_size_printed() {
        let tool = |socket: &str| Tool::Screenshot {
            target: target(socket, "a.png"),
            cursor: true,
            output: false,
        };
        let answer = ServerMessage::Screenshot(Ok(PixelSize::new(1280, 800)));
        let (got, request) = asked(tool, &encoded(&answer));
        assert_eq!(
            got,
            outcome(Exit::Saved, "screenshot ok 1280x800 name=a.png")
        );
        let want = ClientMessage::Screenshot {
            name: "a.png".into(),
            flags: ScreenshotFlags::CURSOR,
        };
        assert_eq!(request, want);

        let answer = ServerMessage::Screenshot(Err(ScreenshotError::Inactive));
        let (got, _) = asked(tool, &encoded(&answer));
        let line = "screenshot failed code=3 (session inactive) name=a.png";
        assert_eq!(got, outcome(Exit::Refused, line));
    }

    #[test]
    fn a_window_list_is_asked_for_and_its_length_printed() {
        let tool = |socket: &str| window_list(socket, "w.json");
        let (got, request) = asked(tool, &encoded(&ServerMessage::WindowList(Ok(3))));
        assert_eq!(
            got,
            outcome(Exit::Saved, "window list ok 3 windows name=w.json")
        );
        let name = "w.json".into();
        assert_eq!(request, ClientMessage::WindowList { name });
    }

    #[test]
    fn a_wrong_name_is_refused_before_connecting() {
        let got = window_list("/nonexistent", "w.png").ask();
        assert_eq!(got, outcome(Exit::Usage, "window list: invalid name"));
    }

    #[test]
    fn a_server_that_is_not_there_does_not_answer_or_makes_no_sense_is_a_failure() {
        assert_eq!(
            window_list("/nonexistent", "w.json").ask().exit,
            Exit::NoAnswer
        );

        let tool = |socket: &str| window_list(socket, "w.json");
        let (closed, _) = asked(tool, &[]);
        assert_eq!(
            closed,
            outcome(Exit::NoAnswer, "window list failed: connection closed")
        );
        let (unreadable, _) = asked(tool, &u32::MAX.to_le_bytes());
        assert_eq!(unreadable.exit, Exit::NoAnswer);

        // The listener takes the connection and nobody serves it.
        let path = PathBuf::from(format!(
            "/tmp/sugarplum-tools-test-{}-silent.sock",
            std::process::id()
        ));
        let _listener = UnixListener::bind(&path).unwrap();
        let silent = window_list(path.to_str().unwrap(), "w.json").ask();
        assert_eq!(
            silent,
            outcome(Exit::NoAnswer, "window list failed: timeout")
        );
        fs::remove_file(&path).unwrap();
    }
}
