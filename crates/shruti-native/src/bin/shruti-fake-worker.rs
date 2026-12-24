//! A worker without a model, for tests of supervision: it speaks the protocol and misbehaves on
//! purpose. `shruti-fake-worker <behaviour> [marker file]`:
//!
//! | Behaviour | On a job |
//! |---|---|
//! | `echo` | answers "heard N samples" |
//! | `crash` | exits with code 3 at once, as a runtime that calls `_Exit` |
//! | `abort` | aborts |
//! | `hang` | never answers |
//! | `garbage` | writes bytes that are not a message |
//! | `wrong-id` | answers another job |
//! | `crash-once` | crashes when the marker file is missing (and makes it), echoes after |
//! | `slow-start` | waits 60 s before saying ready |
//! | `no-start` | exits before saying ready, as a worker whose model is missing |
//! | `noisy-start` | prints a line to stdout before ready, as a chatty native library |
//! | `wide-span` | echoes, and finds speech that ends one sample after the clip |

use std::io::{self, BufReader, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use shruti_core::{Permille, Spoken};
use shruti_native::protocol::{DetectJob, HearJob, JobFailure, SpeechSpan};
use shruti_native::worker::{Engine, serve};

/// The confidence the echo gives.
const ECHO_CONFIDENCE: u16 = 900;

/// How long a hanging worker sleeps between looks at nothing.
const HANG_NAP: Duration = Duration::from_secs(3600);

/// How long `slow-start` waits before it is ready.
const SLOW_START: Duration = Duration::from_secs(60);

/// The ways to misbehave on a job.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OnJob {
    Echo,
    Crash,
    Abort,
    Hang,
    Garbage,
    WrongId,
    WideSpan,
}

/// The fake engine.
struct Fake {
    on_job: OnJob,
}

impl Engine for Fake {
    fn kind(&self) -> &str {
        "fake"
    }

    fn hears(&self) -> bool {
        true
    }

    fn detects(&self) -> bool {
        true
    }

    fn hear(&mut self, job: &HearJob) -> Result<(Spoken, Option<Permille>), JobFailure> {
        misbehave(self.on_job);
        let text = Spoken::new(format!("heard {} samples", job.pcm.len()));
        Ok((text, Permille::new(ECHO_CONFIDENCE)))
    }

    fn detect(&mut self, job: &DetectJob) -> Result<Vec<SpeechSpan>, JobFailure> {
        misbehave(self.on_job);
        let end = u64::try_from(job.pcm.len()).map_err(|_| JobFailure::Error)?;
        let end = if self.on_job == OnJob::WideSpan {
            end.saturating_add(1)
        } else {
            end
        };
        Ok(vec![SpeechSpan { start: 0, end }])
    }
}

/// Does the behaviour's harm, if it has one. `WrongId` is done by the writer below.
fn misbehave(on_job: OnJob) {
    match on_job {
        OnJob::Echo | OnJob::WrongId | OnJob::WideSpan => {}
        OnJob::Crash => std::process::exit(3),
        OnJob::Abort => std::process::abort(),
        OnJob::Hang => loop {
            thread::sleep(HANG_NAP);
        },
        OnJob::Garbage => {
            let mut out = io::stdout().lock();
            let _written = out.write_all(b"this is not a message at all, not even close");
            let _flushed = out.flush();
        }
    }
}

/// Answers with job numbers moved by one, so that no answer matches its job.
struct WrongIds<W: Write> {
    inner: W,
}

impl<W: Write> Write for WrongIds<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let changed = shifted(bytes);
        self.inner.write_all(&changed)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// A whole message with its job number plus one, checksum made again; other bytes as they are.
fn shifted(bytes: &[u8]) -> Vec<u8> {
    use shruti_native::protocol::{Message, decode, encode};
    let moved = match decode(bytes) {
        Ok(Message::Heard {
            id,
            text,
            confidence,
        }) => Message::Heard {
            id: id.wrapping_add(1),
            text,
            confidence,
        },
        Ok(other) => other,
        Err(_) => return bytes.to_vec(),
    };
    encode(&moved).unwrap_or_else(|_| bytes.to_vec())
}

fn main() -> ExitCode {
    let mut words = std::env::args().skip(1);
    let behaviour = words.next().unwrap_or_default();
    let marker = words.next().map(PathBuf::from);
    let on_job = match behaviour.as_str() {
        "echo" | "slow-start" | "noisy-start" => OnJob::Echo,
        "crash" => OnJob::Crash,
        "abort" => OnJob::Abort,
        "hang" => OnJob::Hang,
        "garbage" => OnJob::Garbage,
        "wrong-id" => OnJob::WrongId,
        "wide-span" => OnJob::WideSpan,
        "crash-once" => crash_once(marker),
        "no-start" => return ExitCode::from(2),
        _ => return ExitCode::from(64),
    };
    if behaviour == "slow-start" {
        thread::sleep(SLOW_START);
    }
    if behaviour == "noisy-start" {
        let _written = writeln!(io::stdout(), "loading model...");
    }
    run(Fake { on_job })
}

/// Crash now when the marker is missing (and leave it), echo otherwise.
fn crash_once(marker: Option<PathBuf>) -> OnJob {
    match marker {
        Some(path) if !path.exists() => {
            let _made = std::fs::write(path, b"crashed once");
            OnJob::Crash
        }
        Some(_) | None => OnJob::Echo,
    }
}

/// Serves on stdin and stdout.
fn run(mut fake: Fake) -> ExitCode {
    let mut input = BufReader::new(io::stdin().lock());
    let served = if fake.on_job == OnJob::WrongId {
        let mut output = WrongIds {
            inner: io::stdout().lock(),
        };
        serve(&mut fake, &mut input, &mut output)
    } else {
        serve(&mut fake, &mut input, &mut io::stdout().lock())
    };
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
