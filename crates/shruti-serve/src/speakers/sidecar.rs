//! The Kantha sidecar beside the hub: supervised by `kantha-client` (started at once, restarted
//! with a backoff, `Unavailable` or `Busy` at once), fed heard parts through a bounded queue
//! that drops a part when full, and asked on a thread of its own, so a hearing never waits on
//! it. Each answer (or failure: any failure means "no turns from the sidecar for this part") is
//! kept for the desk, which waits for it at most the budget and a little slack.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kantha_client::{DiarizeRequest, Diarizer, Sidecar, SidecarCommand, Supervision};
use kantha_core::Diarization;

use super::heard::SoundTap;
use crate::config::SidecarPlan;

/// The most answers kept for the desk; past it the lowest go.
const OUTCOMES_MAX: usize = 4_096;

/// What became of a part sent to the sidecar.
#[derive(Clone, Debug)]
pub(super) enum Outcome {
    /// Queued or being diarized since then.
    Waiting(Instant),
    /// Its turns and voice matches, counted from the part's first sample.
    Found(Diarization),
    /// No turns from the sidecar for it.
    Failed,
}

/// The answers by dictation and part.
pub(super) type Outcomes = Arc<Mutex<BTreeMap<(String, u32), Outcome>>>;

/// A part to diarize, or a dictation to forget.
enum Job {
    /// A heard part's samples.
    Part {
        key: (String, u32),
        sound: Vec<i16>,
        sample_rate: u32,
    },
    /// The dictation ended.
    End(u64),
}

/// The queue to the sidecar's thread: what the worlds' ears tap.
pub(super) struct Queue {
    jobs: SyncSender<Job>,
    outcomes: Outcomes,
}

impl Queue {
    /// Starts the sidecar and its thread; parts beyond `queue_max` waiting are dropped.
    pub(super) fn start(plan: &SidecarPlan, budget: Duration, queue_max: usize) -> Arc<Queue> {
        let arguments: Vec<&str> = plan.arguments.iter().map(String::as_str).collect();
        let mut command = SidecarCommand::new(plan.program.clone(), &arguments);
        command.show_errors = plan.show_errors;
        let supervision = Supervision::default();
        let sidecar = Sidecar::start(command, supervision);
        let (jobs, queue) = mpsc::sync_channel(queue_max);
        let outcomes: Outcomes = Arc::default();
        let kept = Arc::clone(&outcomes);
        let _thread = std::thread::Builder::new()
            .name("shruti-kantha".to_owned())
            .spawn(move || diarize_all(&sidecar, &queue, (&kept, budget)));
        Arc::new(Queue { jobs, outcomes })
    }

    /// The answers kept for the desk.
    pub(super) fn outcomes(&self) -> Outcomes {
        Arc::clone(&self.outcomes)
    }

    /// Tells the sidecar a dictation ended; dropped when the queue is full (the sidecar
    /// forgets old sessions by itself).
    pub(super) fn end(&self, session: u64) {
        let _queued = self.jobs.try_send(Job::End(session));
    }
}

impl SoundTap for Queue {
    fn heard(&self, (dictation, part): (&str, u32), sound: &[i16], sample_rate: u32) {
        let key = (dictation.to_owned(), part);
        {
            let mut outcomes = lock(&self.outcomes);
            // A part heard again (a second hearing) is diarized once.
            if outcomes.contains_key(&key) || sound.is_empty() {
                return;
            }
            while outcomes.len() >= OUTCOMES_MAX {
                let _gone = outcomes.pop_first();
            }
            let _none = outcomes.insert(key.clone(), Outcome::Waiting(Instant::now()));
        }
        let job = Job::Part {
            key: key.clone(),
            sound: sound.to_vec(),
            sample_rate,
        };
        if self.jobs.try_send(job).is_err() {
            // Busy: no turns from the sidecar for this part, and nothing waits for them.
            let _old = lock(&self.outcomes).insert(key, Outcome::Failed);
        }
    }
}

/// The session of a dictation with the sidecar: a hash of its id, never the id itself.
pub(super) fn session_of(dictation: &str) -> u64 {
    let mut bytes = b"shruti-kantha-session\0".to_vec();
    bytes.extend_from_slice(dictation.as_bytes());
    shruti_core::fnv1a(&bytes)
}

/// Diarizes each queued part in turn until the queue goes; the sidecar stops after.
fn diarize_all(
    sidecar: &Sidecar,
    queue: &Receiver<Job>,
    (outcomes, budget): (&Outcomes, Duration),
) {
    while let Ok(job) = queue.recv() {
        match job {
            Job::Part {
                key,
                sound,
                sample_rate,
            } => {
                let session = session_of(&key.0);
                let request = DiarizeRequest::new(&sound, sample_rate, session, budget);
                let outcome = sidecar
                    .diarize(&request)
                    .map_or(Outcome::Failed, Outcome::Found);
                let _old = lock(outcomes).insert(key, outcome);
            }
            Job::End(session) => sidecar.end_session(session),
        }
    }
}

/// Locks the answers; a panic elsewhere leaves them usable.
pub(super) fn lock(
    outcomes: &Outcomes,
) -> std::sync::MutexGuard<'_, BTreeMap<(String, u32), Outcome>> {
    outcomes.lock().unwrap_or_else(PoisonError::into_inner)
}
