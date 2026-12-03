//! console: normally goes to the process's stdout/stderr; in tests it is captured in memory.
//!
//! The engine's own output also goes through here (Engine::write), so it can all be intercepted in one place.
//!
//! Like Node, a console line is written exactly as formatted, with no prefix: `console.log('x')`
//! writes `x\n`. log/info/debug go to stdout, warn/error go to stderr, so a program can speak a
//! line protocol on stdout (JSON lines, LSP/MCP stdio, a pipe into another tool) while still
//! reporting problems.

use std::cell::RefCell;
use std::rc::Rc;

use quickjs_oxide::engine::api::core::Stream;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Log,
    Info,
    Warn,
    Error,
}

impl Level {
    /// The stream Node writes this level to.
    pub fn stream(self) -> Stream {
        match self {
            Level::Log | Level::Info => Stream::Stdout,
            Level::Warn | Level::Error => Stream::Stderr,
        }
    }
}

/// What a capturing console has collected: every write in order, tagged with its stream, so the
/// combined text reads like a terminal and each stream can still be checked on its own.
#[derive(Default)]
struct Captured {
    chunks: Vec<(Stream, Vec<u8>)>,
}

#[derive(Clone)]
enum Sink {
    Stdio,
    Capture(Rc<RefCell<Captured>>),
}

#[derive(Clone)]
pub struct Console {
    sink: Sink,
}

impl Console {
    pub fn stdout() -> Self {
        Console { sink: Sink::Stdio }
    }

    pub fn capture() -> Self {
        Console {
            sink: Sink::Capture(Rc::new(RefCell::new(Captured::default()))),
        }
    }

    /// One console line: the text as is plus a newline, on the stream Node uses for `level`.
    pub fn line(&self, level: Level, text: &str) {
        let mut bytes = Vec::with_capacity(text.len() + 1);
        bytes.extend_from_slice(text.as_bytes());
        bytes.push(b'\n');
        self.raw(level.stream(), &bytes);
    }

    /// Raw output (process.stdout.write, the engine's own print); written unchanged.
    pub fn raw(&self, stream: Stream, bytes: &[u8]) {
        match &self.sink {
            Sink::Stdio => {
                use std::io::Write;
                if matches!(stream, Stream::Stderr) {
                    let mut out = std::io::stderr().lock();
                    let _ = out.write_all(bytes);
                    let _ = out.flush();
                } else {
                    let mut out = std::io::stdout().lock();
                    let _ = out.write_all(bytes);
                    let _ = out.flush();
                }
            }
            Sink::Capture(captured) => captured.borrow_mut().chunks.push((stream, bytes.to_vec())),
        }
    }

    /// True when output is collected in memory instead of going to the terminal.
    pub fn is_captured(&self) -> bool {
        matches!(self.sink, Sink::Capture(_))
    }

    /// Retrieve everything captured on both streams, interleaved in the order it was written, as
    /// a terminal showing both would (an empty string in stdio mode).
    pub fn take(&self) -> String {
        let (all, _, _) = self.drain();
        all
    }

    /// Retrieve the captured output split by stream: `(stdout, stderr)`.
    pub fn take_streams(&self) -> (String, String) {
        let (_, stdout, stderr) = self.drain();
        (stdout, stderr)
    }

    pub fn captured_bytes(&self) -> usize {
        match &self.sink {
            Sink::Stdio => 0,
            Sink::Capture(captured) => captured.borrow().chunks.iter().map(|(_, b)| b.len()).sum(),
        }
    }

    fn drain(&self) -> (String, String, String) {
        let Sink::Capture(captured) = &self.sink else {
            return (String::new(), String::new(), String::new());
        };
        let chunks = std::mem::take(&mut captured.borrow_mut().chunks);
        let (mut all, mut stdout, mut stderr) = (Vec::new(), Vec::new(), Vec::new());
        for (stream, bytes) in chunks {
            all.extend_from_slice(&bytes);
            if matches!(stream, Stream::Stderr) {
                stderr.extend_from_slice(&bytes);
            } else {
                stdout.extend_from_slice(&bytes);
            }
        }
        let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
        (text(all), text(stdout), text(stderr))
    }
}
