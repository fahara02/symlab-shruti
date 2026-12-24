//! One running worker process, as the host sees it: its stdin is written by a thread of its own
//! and its stdout read by another, so that no wait on the worker can outlast a deadline. Ending
//! it kills the process, collects its exit and joins both threads.

use std::ffi::OsString;
use std::io::{self, BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::protocol::{Message, ProtocolError, encode};
use crate::wire::{WireError, read_message};

/// Messages read ahead from a worker before the reader thread waits: a worker answers one job at
/// a time, so more than this is a worker gone wrong, and it is stopped when its time is up.
const READ_AHEAD_MAX: usize = 4;

/// How to start a worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerCommand {
    /// The worker program, such as the path of `shruti-native-worker`.
    pub program: PathBuf,
    /// Its arguments: the engine and its model files.
    pub arguments: Vec<OsString>,
    /// Environment variables set for it, beside the host's own (such as `ORT_DYLIB_PATH`).
    pub environment: Vec<(OsString, OsString)>,
    /// Pass the worker's error output on to the host's; off, it is dropped. Native runtimes may
    /// print there; the worker itself never prints sound or text.
    pub show_errors: bool,
}

impl WorkerCommand {
    /// A worker program with arguments; its error output dropped.
    #[must_use]
    pub fn new(program: impl Into<PathBuf>, arguments: &[&str]) -> WorkerCommand {
        WorkerCommand {
            program: program.into(),
            arguments: arguments.iter().map(OsString::from).collect(),
            environment: Vec::new(),
            show_errors: false,
        }
    }
}

/// What waiting for a message gave.
#[derive(Debug)]
pub(crate) enum Received {
    /// A message.
    Message(Message),
    /// The worker's stream ended or broke.
    Gone(WireError),
    /// Nothing before the moment.
    Late,
}

/// A running worker.
pub(crate) struct Process {
    child: Child,
    to_worker: Option<SyncSender<Vec<u8>>>,
    from_worker: Option<Receiver<Result<Message, WireError>>>,
    threads: Vec<JoinHandle<()>>,
    started: Instant,
}

impl Process {
    /// Starts a worker.
    pub(crate) fn spawn(command: &WorkerCommand) -> io::Result<Process> {
        let errors = if command.show_errors {
            Stdio::inherit()
        } else {
            Stdio::null()
        };
        let mut child = Command::new(&command.program)
            .args(&command.arguments)
            .envs(command.environment.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(errors)
            .spawn()?;
        let started = Instant::now();
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            end_child(&mut child);
            return Err(io::Error::other("worker pipes missing"));
        };
        let (to_worker, outgoing) = mpsc::sync_channel(1);
        let (incoming, from_worker) = mpsc::sync_channel(READ_AHEAD_MAX);
        let threads = match start_threads(stdin, stdout, outgoing, incoming) {
            Ok(threads) => threads,
            Err(error) => {
                end_child(&mut child);
                return Err(error);
            }
        };
        Ok(Process {
            child,
            to_worker: Some(to_worker),
            from_worker: Some(from_worker),
            threads,
            started,
        })
    }

    /// The moment it was started.
    pub(crate) const fn started(&self) -> Instant {
        self.started
    }

    /// The worker's process id.
    pub(crate) fn id(&self) -> u32 {
        self.child.id()
    }

    /// Hands an encoded message ([`encoded`]) to the writer thread. False when the worker does
    /// not take it: the writer is still busy with the last one, or gone.
    pub(crate) fn send(&self, bytes: Vec<u8>) -> bool {
        let Some(to_worker) = &self.to_worker else {
            return false;
        };
        match to_worker.try_send(bytes) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
        }
    }

    /// Waits for the next message until `until`.
    pub(crate) fn receive(&self, until: Instant) -> Received {
        let Some(from_worker) = &self.from_worker else {
            return Received::Gone(WireError::Closed);
        };
        let left = until.saturating_duration_since(Instant::now());
        match from_worker.recv_timeout(left) {
            Ok(Ok(message)) => Received::Message(message),
            Ok(Err(error)) => Received::Gone(error),
            Err(RecvTimeoutError::Timeout) => Received::Late,
            Err(RecvTimeoutError::Disconnected) => Received::Gone(WireError::Closed),
        }
    }

    /// Asks the worker to leave, gives it `grace` to do so, then kills it either way.
    pub(crate) fn stop(mut self, grace: Duration) {
        let _sent = encoded(&Message::Stop).is_ok_and(|bytes| self.send(bytes));
        self.to_worker = None;
        let until = Instant::now()
            .checked_add(grace)
            .unwrap_or_else(Instant::now);
        while Instant::now() < until {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                break;
            }
            thread::sleep(STOP_POLL);
        }
    }
}

/// The bytes of a message, encoded by the caller before it is handed over, so that one the
/// protocol cannot carry (a body over its limit) is known at once, not when the writer fails.
///
/// # Errors
///
/// Why the protocol cannot carry it.
pub(crate) fn encoded(message: &Message) -> Result<Vec<u8>, ProtocolError> {
    encode(message)
}

/// How often a stopping worker is looked at.
const STOP_POLL: Duration = Duration::from_millis(5);

impl Drop for Process {
    fn drop(&mut self) {
        self.to_worker = None;
        end_child(&mut self.child);
        self.from_worker = None;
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

/// Starts the writer and the reader thread.
fn start_threads(
    stdin: ChildStdin,
    stdout: ChildStdout,
    outgoing: Receiver<Vec<u8>>,
    incoming: SyncSender<Result<Message, WireError>>,
) -> io::Result<Vec<JoinHandle<()>>> {
    Ok(vec![writer(stdin, outgoing)?, reader(stdout, incoming)?])
}

/// The thread that writes encoded messages to the worker's stdin until the channel closes or
/// the pipe breaks.
fn writer(stdin: ChildStdin, outgoing: Receiver<Vec<u8>>) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("shruti-worker-writer".to_owned())
        .spawn(move || {
            let mut out = BufWriter::new(stdin);
            for bytes in outgoing {
                if out.write_all(&bytes).and_then(|()| out.flush()).is_err() {
                    return;
                }
            }
        })
}

/// The thread that reads the worker's stdout until it ends or breaks; the error ends it too.
fn reader(
    stdout: ChildStdout,
    incoming: SyncSender<Result<Message, WireError>>,
) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("shruti-worker-reader".to_owned())
        .spawn(move || {
            let mut input = BufReader::new(stdout);
            // Bounded by the stream: it ends when the worker's stdout closes, and the worker is
            // killed at the latest when its process is ended.
            loop {
                let read = read_message(&mut input);
                let last = read.is_err();
                if incoming.send(read).is_err() || last {
                    return;
                }
            }
        })
}
