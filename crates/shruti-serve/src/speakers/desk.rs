//! The speakers' desk: one thread that turns committed phrases into `speakers` messages.
//!
//! 1. The hub's watcher ([`Watchers`]) sees each call's steps after they were journalled, under
//!    the dictation's lock. For every phrase it only queues what the desk needs (a bounded
//!    queue; full, the part has no speakers); the phrase goes out at once, as always.
//! 2. The desk takes each dictation's phrases in order. A part sent to the sidecar waits for its
//!    answer at most the budget and a little slack; a part the sidecar never got (busy, none,
//!    failing) waits for nothing.
//! 3. It resolves the part with the dictation's Kantha resolver and gives the hub its speakers
//!    without waiting: a dictation busy hearing is tried again on the next round.
//! 4. When a dictation finishes, its resolver, turns and sidecar session are forgotten.

use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kantha_core::{MergeSettings, Resolver, samples_from_ms};
use shruti_core::{EventKind, Phrase};
use shruti_server::{Delivered, DictationId, Observe, Observed, Role, Speakers, WeakHub};

use super::heard::Ears;
use super::resolve::{PartEvidence, resolve};
use super::sidecar::{self, Outcome, Outcomes, Queue};
use crate::config::KanthaPlan;
use crate::marks::Marks;
use crate::metrics::Metrics;

/// Phrases waiting for the desk at most; past it a phrase has no speakers.
const JOBS_MAX: usize = 1_024;
/// How often the desk looks again at what waits.
const ROUND: Duration = Duration::from_millis(25);
/// Time beyond the budget an answer of the sidecar is waited for.
const SLACK: Duration = Duration::from_millis(250);
/// Dictations the desk keeps a resolver for at most; past it the one quiet longest goes.
const DICTATIONS_MAX: usize = 4_096;
/// Speakers waiting for a busy dictation at most; past it the oldest go.
const UNDELIVERED_MAX: usize = 4_096;

/// What the watcher queues for the desk.
enum Job {
    /// A committed phrase.
    Phrase(Box<PhraseJob>),
    /// A dictation finished.
    Finished(DictationId),
}

/// What the desk needs of a committed phrase.
struct PhraseJob {
    dictation: DictationId,
    part: u32,
    start: u64,
    length: u64,
    times: Vec<(u64, u64)>,
    recogniser: String,
    sample_rate: u32,
    committed: Instant,
}

/// The desk, as the watcher and the server hold it.
pub(super) struct Desk {
    jobs: SyncSender<Job>,
    hub: Arc<Mutex<WeakHub>>,
}

impl Desk {
    /// Starts the desk's thread, and the sidecar when the plan has one (its sound tapped from
    /// `ears`).
    pub(super) fn start(plan: &KanthaPlan, ears: Arc<Ears>, marks: Arc<Marks>) -> Arc<Desk> {
        let queue = plan
            .sidecar
            .as_ref()
            .map(|sidecar| Queue::start(sidecar, plan.budget, plan.queue_max));
        if let Some(queue) = &queue {
            let tap: Arc<dyn super::SoundTap> = Arc::<Queue>::clone(queue);
            ears.tap(tap);
        }
        let (jobs, receiver) = mpsc::sync_channel(JOBS_MAX);
        let hub = Arc::new(Mutex::new(WeakHub::default()));
        let mut worker = Worker {
            hub: Arc::clone(&hub),
            ears,
            marks,
            queue,
            wait: plan.budget.saturating_add(SLACK),
            join_gap_ms: plan.join_gap_ms,
            dictations: BTreeMap::new(),
            undelivered: VecDeque::new(),
        };
        let _thread = std::thread::Builder::new()
            .name("shruti-speakers".to_owned())
            .spawn(move || worker.run(&receiver));
        Arc::new(Desk { jobs, hub })
    }

    /// Gives the desk the hub it sends speakers to.
    pub(super) fn connect(&self, hub: WeakHub) {
        *self.hub.lock().unwrap_or_else(PoisonError::into_inner) = hub;
    }

    /// Queues the phrases and endings of one call; never waits.
    fn steps(&self, observed: &Observed<'_>) {
        if !observed.journalled {
            return;
        }
        let events = observed.steps.iter().flat_map(|step| step.events.iter());
        for event in events {
            let job = if let EventKind::Phrase(phrase) = &event.kind {
                let recogniser = observed
                    .settings
                    .recogniser(phrase.recogniser)
                    .map(|recogniser| recogniser.name().to_owned())
                    .unwrap_or_default();
                let rate = observed.settings.sample_rate().0;
                let job = phrase_job(observed.dictation, phrase, (recogniser, rate));
                Job::Phrase(Box::new(job))
            } else if matches!(event.kind, EventKind::Finished { .. }) {
                Job::Finished(observed.dictation.clone())
            } else {
                continue;
            };
            // Full: this part has no speakers; nothing waits.
            let _queued = self.jobs.try_send(job);
        }
    }
}

/// What the desk needs of a phrase.
fn phrase_job(
    dictation: &DictationId,
    phrase: &Phrase,
    (recogniser, sample_rate): (String, u32),
) -> PhraseJob {
    PhraseJob {
        dictation: dictation.clone(),
        part: phrase.part.0,
        start: phrase.start.0,
        length: phrase.length.0,
        times: phrase
            .times
            .iter()
            .map(|time| (time.from.0, time.to.0))
            .collect(),
        recogniser,
        sample_rate,
        committed: Instant::now(),
    }
}

/// The hub's watcher with speakers on: the metrics, and the desk.
pub(super) struct Watchers {
    metrics: Arc<Metrics>,
    desk: Arc<Desk>,
}

impl Watchers {
    /// The metrics and the desk, both watching.
    pub(super) fn new(metrics: Arc<Metrics>, desk: Arc<Desk>) -> Watchers {
        Watchers { metrics, desk }
    }
}

impl Observe for Watchers {
    fn steps(&self, observed: &Observed<'_>) {
        self.metrics.steps(observed);
        self.desk.steps(observed);
    }

    fn attached(&self, role: Role) {
        self.metrics.attached(role);
    }

    fn detached(&self, role: Role) {
        self.metrics.detached(role);
    }

    fn too_slow(&self, role: Role) {
        self.metrics.too_slow(role);
    }

    fn handed_over(&self, timed_out: bool) {
        self.metrics.handed_over(timed_out);
    }
}

/// A dictation as the desk keeps it.
struct DictationDesk {
    resolver: Resolver,
    session: u64,
    waiting: VecDeque<PhraseJob>,
    touched: Instant,
}

/// The desk's thread.
struct Worker {
    hub: Arc<Mutex<WeakHub>>,
    ears: Arc<Ears>,
    marks: Arc<Marks>,
    queue: Option<Arc<Queue>>,
    wait: Duration,
    join_gap_ms: u64,
    dictations: BTreeMap<DictationId, DictationDesk>,
    undelivered: VecDeque<(DictationId, Speakers)>,
}

impl Worker {
    /// Takes jobs until the desk goes, looking again at what waits every round.
    fn run(&mut self, jobs: &Receiver<Job>) {
        loop {
            match jobs.recv_timeout(ROUND) {
                Ok(Job::Phrase(job)) => self.take(*job),
                Ok(Job::Finished(dictation)) => self.finish(&dictation),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.settle();
            self.deliver();
        }
    }

    /// Puts a phrase behind its dictation's earlier ones.
    fn take(&mut self, job: PhraseJob) {
        if !self.dictations.contains_key(&job.dictation) && self.dictations.len() >= DICTATIONS_MAX
        {
            let quietest = self
                .dictations
                .iter()
                .min_by_key(|(_, desk)| desk.touched)
                .map(|(id, _)| id.clone());
            if let Some(id) = quietest {
                self.finish(&id);
            }
        }
        let settings = MergeSettings::default()
            .with_join_gap_samples(samples_from_ms(self.join_gap_ms, job.sample_rate));
        let desk = self
            .dictations
            .entry(job.dictation.clone())
            .or_insert_with(|| DictationDesk {
                resolver: Resolver::new(settings),
                session: sidecar::session_of(job.dictation.as_str()),
                waiting: VecDeque::new(),
                touched: Instant::now(),
            });
        desk.touched = Instant::now();
        desk.waiting.push_back(job);
    }

    /// Resolves every phrase whose turn has come, in order within each dictation.
    fn settle(&mut self) {
        let outcomes = self.queue.as_ref().map(|queue| queue.outcomes());
        let mut ready: Vec<(DictationId, Speakers)> = Vec::new();
        for (id, desk) in &mut self.dictations {
            while let Some(job) = desk.waiting.front() {
                let Some(found) = answer(outcomes.as_ref(), job, self.wait) else {
                    break;
                };
                let role = self
                    .marks
                    .of(id.as_str(), job.part)
                    .and_then(|mark| mark.label);
                let provider = self.ears.take((id.as_str(), job.part), &job.recogniser);
                let evidence = PartEvidence {
                    part: job.part,
                    start: job.start,
                    length: job.length,
                    role: role.as_deref(),
                    times: &job.times,
                    provider: &provider,
                    clusters: found.as_ref(),
                    session: desk.session,
                };
                if let Some(speakers) = resolve(&mut desk.resolver, &evidence) {
                    ready.push((id.clone(), speakers));
                }
                let _done = desk.waiting.pop_front();
            }
        }
        self.undelivered.extend(ready);
        while self.undelivered.len() > UNDELIVERED_MAX {
            let _gone = self.undelivered.pop_front();
        }
    }

    /// Gives the hub what is ready; a busy dictation's speakers wait for the next round.
    fn deliver(&mut self) {
        if self.undelivered.is_empty() {
            return;
        }
        let hub = self
            .hub
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .upgrade();
        let Some(hub) = hub else {
            return;
        };
        let mut busy: Vec<DictationId> = Vec::new();
        let mut left = VecDeque::new();
        for (id, speakers) in self.undelivered.drain(..) {
            // Speakers of one dictation keep their order behind a busy one.
            if busy.contains(&id) {
                left.push_back((id, speakers));
                continue;
            }
            if hub.speakers(&id, speakers.clone()) == Delivered::Busy {
                busy.push(id.clone());
                left.push_back((id, speakers));
            }
        }
        self.undelivered = left;
    }

    /// Forgets a dictation that finished.
    fn finish(&mut self, dictation: &DictationId) {
        if let Some(desk) = self.dictations.remove(dictation)
            && let Some(queue) = &self.queue
        {
            queue.end(desk.session);
        }
        self.ears.forget(dictation.as_str());
        if let Some(queue) = &self.queue {
            sidecar::lock(&queue.outcomes()).retain(|(owner, _), _| owner != dictation.as_str());
        }
    }
}

/// Whether a phrase's turn has come, and the sidecar's answer for it: `None` while the
/// sidecar may still answer in time; `Some(None)` when there is no answer to wait for.
fn answer(
    outcomes: Option<&Outcomes>,
    job: &PhraseJob,
    wait: Duration,
) -> Option<Option<kantha_core::Diarization>> {
    let Some(outcomes) = outcomes else {
        return Some(None);
    };
    let key = (job.dictation.as_str().to_owned(), job.part);
    let mut kept = sidecar::lock(outcomes);
    match kept.get(&key) {
        Some(Outcome::Waiting(since))
            if since.elapsed() < wait && job.committed.elapsed() < wait =>
        {
            None
        }
        Some(Outcome::Found(found)) => {
            let found = found.clone();
            let _done = kept.remove(&key);
            Some(Some(found))
        }
        Some(Outcome::Waiting(_) | Outcome::Failed) | None => {
            let _done = kept.remove(&key);
            Some(None)
        }
    }
}
