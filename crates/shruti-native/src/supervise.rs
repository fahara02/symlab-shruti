//! A native recogniser in a supervised worker process. One job at a time; every job has a
//! deadline. A worker that crashes, aborts, hangs, or answers what is not an answer is killed,
//! the job is answered with a failure, and a new worker is started at once (within a bounded
//! number of restarts), so its model loads while the host goes on. A job the protocol cannot
//! carry (a body over its limit) is refused before anything is sent. A worker killed because a
//! job outlasted its budget is replaced without using up the restart budget: a slow part is not
//! a crash. Crashes, broken answers and starts that never become ready do use it up.

use std::time::{Duration, Instant};

use shruti_hear::{HearFailure, Heard, Recognise, Request, refuse_empty};

use crate::process::{Process, Received, WorkerCommand, encoded};
use crate::protocol::{DetectJob, HearJob, JobFailure, Message, SpeechSpan};
use crate::restarts::{Restarts, Supervision};
use crate::wire::WireError;

/// What the supervisor counted, for measurement. No sound and no text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct WorkerCounts {
    /// Workers started, the first included.
    pub starts: u32,
    /// Workers that ended by themselves (crash, abort, exit) or broke their stream.
    pub crashes: u32,
    /// Workers killed because a job or a start outlasted its time.
    pub hangs: u32,
    /// Of those, workers killed because a job outlasted its budget; they are replaced without
    /// using up the restart budget.
    pub timeouts: u32,
    /// Workers killed because they answered what is not an answer.
    pub broken: u32,
    /// Starts refused because the restart budget was used up.
    pub starts_refused: u32,
    /// Time from start to ready of the last worker that became ready.
    pub last_start: Option<Duration>,
}

/// The state of the worker.
enum State {
    /// No worker.
    Down,
    /// Started, its engine loading.
    Starting(Process),
    /// Ready for a job.
    Ready(Process),
}

/// A recogniser that runs in a worker process. See the module comment.
pub struct NativeRecogniser {
    command: WorkerCommand,
    supervision: Supervision,
    restarts: Restarts,
    state: State,
    next_job: u64,
    counts: WorkerCounts,
}

impl NativeRecogniser {
    /// Starts the worker now, so its model loads before the first job.
    #[must_use]
    pub fn start(command: WorkerCommand, supervision: Supervision) -> NativeRecogniser {
        let mut recogniser = NativeRecogniser {
            command,
            restarts: Restarts::new(supervision),
            supervision,
            state: State::Down,
            next_job: 0,
            counts: WorkerCounts::default(),
        };
        let _running = recogniser.spawn();
        recogniser
    }

    /// Waits until the worker is ready, at most `timeout`; returns its start time.
    ///
    /// # Errors
    ///
    /// Why it is not ready.
    pub fn wait_ready(&mut self, timeout: Duration) -> Result<Duration, HearFailure> {
        let until = deadline(timeout);
        let _ready = self.ready(until)?;
        self.counts.last_start.ok_or(HearFailure::Unavailable)
    }

    /// What the supervisor counted.
    #[must_use]
    pub const fn counts(&self) -> WorkerCounts {
        self.counts
    }

    /// The process id of the current worker, if one runs.
    #[must_use]
    pub fn worker_id(&self) -> Option<u32> {
        match &self.state {
            State::Down => None,
            State::Starting(process) | State::Ready(process) => Some(process.id()),
        }
    }

    /// Finds the speech in a clip, with an engine that detects.
    ///
    /// # Errors
    ///
    /// Why it was not done, as for [`Recognise::hear`].
    pub fn detect(
        &mut self,
        sound: &[i16],
        sample_rate: shruti_core::SampleRate,
        budget: shruti_core::DurationMs,
    ) -> Result<Vec<SpeechSpan>, HearFailure> {
        if sound.is_empty() {
            return Err(HearFailure::EmptyClip);
        }
        let until = deadline(Duration::from_millis(budget.0));
        let id = self.job_id();
        let job = Message::Detect(DetectJob {
            id,
            sample_rate,
            pcm: sound.to_vec(),
        });
        let samples = u64::try_from(sound.len()).unwrap_or(u64::MAX);
        match self.exchange(job, id, until)? {
            Message::Speech { spans, .. } if within_clip(&spans, samples) => Ok(spans),
            Message::Speech { .. } => Err(self.broke()),
            Message::Ready { .. }
            | Message::Hear(_)
            | Message::Heard { .. }
            | Message::Detect(_)
            | Message::Failed { .. }
            | Message::Stop => Err(self.broke()),
        }
    }

    /// Ends the worker politely, then for sure.
    pub fn stop(&mut self) {
        match std::mem::replace(&mut self.state, State::Down) {
            State::Down => {}
            State::Starting(process) | State::Ready(process) => {
                process.stop(self.supervision.stop_grace);
            }
        }
    }

    /// A new job number.
    fn job_id(&mut self) -> u64 {
        self.next_job = self.next_job.wrapping_add(1);
        self.next_job
    }

    /// Sends a job and waits for its answer, until `until`. A job the protocol cannot carry is
    /// refused at once; a failure of the worker ends it and starts the next one.
    fn exchange(&mut self, job: Message, id: u64, until: Instant) -> Result<Message, HearFailure> {
        let bytes = encoded(&job).map_err(|_| HearFailure::Refused)?;
        drop(job);
        let process = self.ready(until)?;
        if !process.send(bytes) {
            return Err(self.restart(HearFailure::Crashed));
        }
        match process.receive(until) {
            Received::Message(Message::Failed {
                id: answered,
                reason,
            }) if answered == id => Err(match reason {
                JobFailure::Refused => HearFailure::Refused,
                JobFailure::Error => HearFailure::Error,
            }),
            Received::Message(message) if answers(&message, id) => Ok(message),
            Received::Message(_) | Received::Gone(WireError::Protocol(_)) => Err(self.broke()),
            Received::Gone(_) => Err(self.restart(HearFailure::Crashed)),
            Received::Late => Err(self.restart(HearFailure::TimedOut)),
        }
    }

    /// The ready worker, waiting for its start until `until` at most.
    fn ready(&mut self, until: Instant) -> Result<&Process, HearFailure> {
        if matches!(self.state, State::Down) && !self.spawn() {
            return Err(HearFailure::Unavailable);
        }
        if let State::Starting(process) = &self.state {
            let start_until = process
                .started()
                .checked_add(self.supervision.start_budget)
                .unwrap_or(until);
            let waited = process.receive(until.min(start_until));
            self.started(waited, until >= start_until)?;
        }
        match &self.state {
            State::Ready(process) => Ok(process),
            State::Down | State::Starting(_) => Err(HearFailure::Unavailable),
        }
    }

    /// Takes what a starting worker said; `start_over` is true when its start budget is spent.
    fn started(&mut self, waited: Received, start_over: bool) -> Result<(), HearFailure> {
        match waited {
            Received::Message(Message::Ready { .. }) => {
                if let State::Starting(process) = std::mem::replace(&mut self.state, State::Down) {
                    self.counts.last_start = Some(process.started().elapsed());
                    self.state = State::Ready(process);
                }
                Ok(())
            }
            Received::Message(_) | Received::Gone(WireError::Protocol(_)) => Err(self.broke()),
            Received::Gone(_) => {
                self.counts.crashes = self.counts.crashes.saturating_add(1);
                self.state = State::Down;
                Err(HearFailure::Unavailable)
            }
            Received::Late if start_over => Err(self.restart(HearFailure::Unavailable)),
            Received::Late => Err(HearFailure::TimedOut),
        }
    }

    /// Starts a worker if the restart budget allows; true when one runs.
    fn spawn(&mut self) -> bool {
        if !self.restarts.allow(Instant::now()) {
            self.counts.starts_refused = self.counts.starts_refused.saturating_add(1);
            return false;
        }
        self.spawn_now()
    }

    /// Starts a worker, whatever the restart budget; true when one runs.
    fn spawn_now(&mut self) -> bool {
        match Process::spawn(&self.command) {
            Ok(process) => {
                self.counts.starts = self.counts.starts.saturating_add(1);
                self.state = State::Starting(process);
                true
            }
            Err(_) => false,
        }
    }

    /// Notes a worker that answered what is not an answer, and replaces it.
    fn broke(&mut self) -> HearFailure {
        self.counts.broken = self.counts.broken.saturating_add(1);
        self.replace();
        HearFailure::Broken
    }

    /// Notes a worker that crashed or hung, and replaces it; returns `failure`. A job that
    /// timed out is replaced outside the restart budget.
    fn restart(&mut self, failure: HearFailure) -> HearFailure {
        match failure {
            HearFailure::TimedOut => {
                self.counts.hangs = self.counts.hangs.saturating_add(1);
                self.counts.timeouts = self.counts.timeouts.saturating_add(1);
                self.state = State::Down;
                let _running = self.spawn_now();
                return failure;
            }
            HearFailure::Unavailable => {
                self.counts.hangs = self.counts.hangs.saturating_add(1);
            }
            HearFailure::EmptyClip
            | HearFailure::Refused
            | HearFailure::Crashed
            | HearFailure::Broken
            | HearFailure::Error
            | HearFailure::BudgetSpent
            | HearFailure::Auth { .. }
            | HearFailure::Quota { .. }
            | HearFailure::Tls
            | HearFailure::Rejected { .. } => {
                self.counts.crashes = self.counts.crashes.saturating_add(1)
            }
            // A failure added after this crate was written counts as a crash.
            _ => self.counts.crashes = self.counts.crashes.saturating_add(1),
        }
        self.replace();
        failure
    }

    /// Kills the worker and starts the next one at once.
    fn replace(&mut self) {
        self.state = State::Down;
        let _running = self.spawn();
    }
}

impl Recognise for NativeRecogniser {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        refuse_empty(request)?;
        let until = deadline(Duration::from_millis(request.budget.0));
        let id = self.job_id();
        let job = Message::Hear(HearJob {
            id,
            sample_rate: request.sample_rate,
            language: request.language.to_owned(),
            words: request.words.to_vec(),
            pcm: request.sound.to_vec(),
        });
        match self.exchange(job, id, until)? {
            Message::Heard {
                text, confidence, ..
            } => Ok(Heard { text, confidence }),
            Message::Ready { .. }
            | Message::Hear(_)
            | Message::Detect(_)
            | Message::Speech { .. }
            | Message::Failed { .. }
            | Message::Stop => Err(self.broke()),
        }
    }
}

impl Drop for NativeRecogniser {
    fn drop(&mut self) {
        self.stop();
    }
}

/// True when a message is the answer (text or speech) to job `id`.
const fn answers(message: &Message, id: u64) -> bool {
    match message {
        Message::Heard { id: answered, .. } | Message::Speech { id: answered, .. } => {
            *answered == id
        }
        Message::Ready { .. }
        | Message::Hear(_)
        | Message::Detect(_)
        | Message::Failed { .. }
        | Message::Stop => false,
    }
}

/// True when every stretch of speech is within a clip of `samples` samples, does not end before
/// it starts, and does not start before the one before it ends.
fn within_clip(spans: &[SpeechSpan], samples: u64) -> bool {
    let mut previous_end = 0_u64;
    spans.iter().all(|span| {
        let fits = previous_end <= span.start && span.start <= span.end && span.end <= samples;
        previous_end = span.end;
        fits
    })
}

/// The moment `budget` from now; now when it cannot be counted (past the end of time).
fn deadline(budget: Duration) -> Instant {
    let now = Instant::now();
    now.checked_add(budget).unwrap_or(now)
}
