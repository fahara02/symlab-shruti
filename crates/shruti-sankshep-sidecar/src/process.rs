//! One running sidecar, as the hub sees it: its stdin is written by a thread of its own and its
//! stdout read by another, so no wait on it can outlast a deadline. Dropping it kills the
//! process, collects its exit and joins both threads.

use std::ffi::OsString;
use std::io::{self, BufReader, BufWriter};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use crate::wire::{REPLY_BYTES_MAX, read_body, write_framed};

/// Bodies read ahead before the reader waits: the sidecar answers one part at a time, so more
/// than this is a sidecar gone wrong, and it is replaced when its time is up.
const READ_AHEAD_MAX: usize = 4;

/// How to start a sidecar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidecarCommand {
    /// The program, such as the path of `shruti-sankshep-sidecar`.
    pub program: PathBuf,
    /// Its arguments.
    pub arguments: Vec<OsString>,
    /// Pass its error output on to the hub's; off, it is dropped. It never prints sound.
    pub show_errors: bool,
}

impl SidecarCommand {
    /// A program with arguments; its error output dropped.
    #[must_use]
    pub fn new(program: impl Into<PathBuf>, arguments: &[&str]) -> SidecarCommand {
        SidecarCommand {
            program: program.into(),
            arguments: arguments.iter().map(OsString::from).collect(),
            show_errors: false,
        }
    }
}

/// What waiting for a body gave.
#[derive(Debug)]
pub(crate) enum Received {
    /// A body.
    Body(Vec<u8>),
    /// The stream ended or broke.
    Gone,
    /// Nothing before the moment.
    Late,
}

/// A running sidecar.
pub(crate) struct Process {
    child: Child,
    to_sidecar: Option<SyncSender<Vec<u8>>>,
    from_sidecar: Option<Receiver<io::Result<Vec<u8>>>>,
    threads: Vec<JoinHandle<()>>,
}

impl Process {
    /// Starts a sidecar.
    pub(crate) fn spawn(command: &SidecarCommand) -> io::Result<Process> {
        let errors = if command.show_errors {
            Stdio::inherit()
        } else {
            Stdio::null()
        };
        let mut child = Command::new(&command.program)
            .args(&command.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(errors)
            .spawn()?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            end_child(&mut child);
            return Err(io::Error::other("sidecar pipes missing"));
        };
        let (to_sidecar, outgoing) = mpsc::sync_channel(1);
        let (incoming, from_sidecar) = mpsc::sync_channel(READ_AHEAD_MAX);
        let threads = match (writer(stdin, outgoing), reader(stdout, incoming)) {
            (Ok(write), Ok(read)) => vec![write, read],
            (Err(error), _) | (_, Err(error)) => {
                end_child(&mut child);
                return Err(error);
            }
        };
        Ok(Process {
            child,
            to_sidecar: Some(to_sidecar),
            from_sidecar: Some(from_sidecar),
            threads,
        })
    }

    /// Hands framed bytes to the writer thread. False when the sidecar does not take them.
    pub(crate) fn send(&self, bytes: Vec<u8>) -> bool {
        let Some(to_sidecar) = &self.to_sidecar else {
            return false;
        };
        match to_sidecar.try_send(bytes) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
        }
    }

    /// Waits for the next body until `until`.
    pub(crate) fn receive(&self, until: Instant) -> Received {
        let Some(from_sidecar) = &self.from_sidecar else {
            return Received::Gone;
        };
        let left = until.saturating_duration_since(Instant::now());
        match from_sidecar.recv_timeout(left) {
            Ok(Ok(body)) => Received::Body(body),
            Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => Received::Gone,
            Err(RecvTimeoutError::Timeout) => Received::Late,
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.to_sidecar = None;
        end_child(&mut self.child);
        self.from_sidecar = None;
        for thread in self.threads.drain(..) {
            let _joined = thread.join();
        }
    }
}

/// Kills a child and collects its exit, so no zombie is left. A child already gone is fine.
fn end_child(child: &mut Child) {
    let _killed = child.kill();
    let _status = child.wait();
}

/// The thread that writes framed bytes to the sidecar until the channel closes or the pipe
/// breaks.
fn writer(stdin: ChildStdin, outgoing: Receiver<Vec<u8>>) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("shruti-sankshep-writer".to_owned())
        .spawn(move || {
            let mut out = BufWriter::new(stdin);
            for bytes in outgoing {
                if write_framed(&mut out, &bytes).is_err() {
                    return;
                }
            }
        })
}

/// The thread that reads bodies from the sidecar until its stdout ends or breaks.
fn reader(
    stdout: ChildStdout,
    incoming: SyncSender<io::Result<Vec<u8>>>,
) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("shruti-sankshep-reader".to_owned())
        .spawn(move || {
            let mut input = BufReader::new(stdout);
            // Bounded by the stream: it ends when the sidecar's stdout closes, and the sidecar
            // is killed at the latest when its process is dropped.
            loop {
                let read = match read_body(&mut input, REPLY_BYTES_MAX) {
                    Ok(Some(body)) => Ok(body),
                    Ok(None) => Err(io::ErrorKind::UnexpectedEof.into()),
                    Err(error) => Err(error),
                };
                let last = read.is_err();
                if incoming.send(read).is_err() || last {
                    return;
                }
            }
        })
}
