//! Monitoring numbers, without any text or sound: the hub's watcher ([`shruti_server::Observe`])
//! counts every call's steps (events by kind, phrases, parts not heard, recogniser faults by
//! recogniser and kind, placements, questions, live-word flicker), sessions by role, sessions
//! closed as too slow and journal appends; the recognisers of the binary report each hearing and
//! its time; the transports note when a cut was sent, for the time from cut to phrase. Names of
//! recognisers come from the settings; nothing a person said is ever kept here, only counts and
//! hashes of words to see live words change.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use shruti_core::{
    EventKind, Failure, Gap, LiveWords, NotHeardReason, RecogniserNo, Settings, Step, fnv1a,
};
use shruti_json::step::{answer_fault_json, placement_fault_json};
use shruti_server::{DictationId, Observe, Observed, Role};

use crate::histogram::Histogram;

pub(crate) mod failures;

pub(crate) use failures::outcome_of;
use failures::{Details, FailureLog};

/// Pending cuts and last live words kept at most: one entry per open part of every dictation of
/// a large hub. Past it the oldest knowledge is dropped, never the counts.
const REMEMBERED_MAX: usize = 4096;

/// The counts. Every field is a count or a histogram; no text.
#[derive(Default)]
pub(crate) struct Counts {
    pub(crate) steps: u64,
    pub(crate) events: BTreeMap<&'static str, u64>,
    pub(crate) phrases: u64,
    pub(crate) not_heard: BTreeMap<&'static str, u64>,
    pub(crate) hearings: BTreeMap<(String, &'static str), u64>,
    pub(crate) recogniser_faults: BTreeMap<(String, &'static str, String), u64>,
    /// Every failure of a recogniser (a router's members included), by name, reason and HTTP
    /// status.
    pub(crate) recogniser_failures: BTreeMap<(String, &'static str, Option<u16>), u64>,
    /// The spend books of Setu's routers, by router name: seconds of sound sent per member.
    pub(crate) spend_books: Vec<(String, shruti_setu::SpendBook)>,
    pub(crate) placements_taken: u64,
    pub(crate) placements_refused: BTreeMap<String, u64>,
    pub(crate) left_not_placed: BTreeMap<String, u64>,
    pub(crate) words_not_placed: u64,
    pub(crate) questions_asked: u64,
    pub(crate) questions_answered: u64,
    pub(crate) sessions: BTreeMap<&'static str, u64>,
    pub(crate) too_slow: BTreeMap<&'static str, u64>,
    pub(crate) journal_appends: u64,
    pub(crate) journal_failures: u64,
    pub(crate) live_updates: u64,
    pub(crate) live_flicker: u64,
    /// Streams of the live pass opened.
    pub(crate) live_streams_opened: u64,
    /// Streams of the live pass that failed or could not be opened.
    pub(crate) live_stream_failures: u64,
    /// Sound dropped from the live pass, in milliseconds.
    pub(crate) live_dropped_ms: u64,
    pub(crate) cut_to_phrase: Histogram,
    pub(crate) hearing: BTreeMap<String, Histogram>,
}

/// What is remembered between calls: when cuts were sent, and the live words last shown (as
/// hashes), to time phrases and see flicker.
#[derive(Default)]
struct Memory {
    cuts: HashMap<(DictationId, u32), Instant>,
    shown: HashMap<DictationId, (u32, Vec<u64>)>,
}

/// The monitoring numbers of a server. Share it with `Arc`.
#[derive(Default)]
pub struct Metrics {
    counts: Mutex<Counts>,
    memory: Mutex<Memory>,
    /// The live pass's kill switch: true while live words are stopped for every dictation.
    live_stopped: std::sync::atomic::AtomicBool,
    /// Draining, the last drain's time and the time to ready ([`crate::drain`]).
    pub(crate) phases: Mutex<crate::drain::Phases>,
    /// The telemetry of the budgets, traces, device stats and alerts ([`crate::nadi`]).
    nadi: crate::nadi::Nadi,
    /// When each recogniser's failures of each reason were last logged.
    failure_log: Mutex<FailureLog>,
    /// The reasons of failures waiting for the engine's `hearingFailed` fault.
    details: Mutex<Details>,
}

impl Metrics {
    /// No counts yet.
    #[must_use]
    pub fn new() -> Metrics {
        Metrics::default()
    }

    /// No counts yet, with this telemetry (its `site` label).
    #[must_use]
    pub fn with_nadi(nadi: crate::nadi::Nadi) -> Metrics {
        Metrics {
            nadi,
            ..Metrics::default()
        }
    }

    /// The telemetry of the budgets, traces, device stats and alerts.
    #[must_use]
    pub fn nadi(&self) -> &crate::nadi::Nadi {
        &self.nadi
    }

    /// A cut was sent for this part now: its phrase is timed from here.
    pub fn cut_sent(&self, dictation: &DictationId, part: u32) {
        let mut memory = lock(&self.memory);
        if memory.cuts.len() >= REMEMBERED_MAX {
            memory.cuts.clear();
        }
        let _earlier = memory
            .cuts
            .insert((dictation.clone(), part), Instant::now());
    }

    /// A cut noted by [`Metrics::cut_sent`] was not taken: it is not timed.
    pub fn cut_withdrawn(&self, dictation: &DictationId, part: u32) {
        let _forgotten = lock(&self.memory).cuts.remove(&(dictation.clone(), part));
    }

    /// Cuts waiting for their phrase.
    #[must_use]
    pub fn cuts_remembered(&self) -> usize {
        lock(&self.memory).cuts.len()
    }

    /// Stops (or starts again) the live pass of every dictation at once: nothing more is sent to
    /// the live recogniser. The record path is not touched.
    pub fn stop_live(&self, stopped: bool) {
        self.live_stopped
            .store(stopped, std::sync::atomic::Ordering::SeqCst);
    }

    /// Whether the live pass is stopped.
    #[must_use]
    pub fn live_stopped(&self) -> bool {
        self.live_stopped.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Counts what streams of the live pass did since the last report: `opened` and `failed`
    /// streams, and `dropped_ms` of sound dropped from the live pass.
    pub fn live_streamed(&self, (opened, failed, dropped_ms): (u64, u64, u64)) {
        let mut counts = lock(&self.counts);
        counts.live_streams_opened = counts.live_streams_opened.saturating_add(opened);
        counts.live_stream_failures = counts.live_stream_failures.saturating_add(failed);
        counts.live_dropped_ms = counts.live_dropped_ms.saturating_add(dropped_ms);
    }

    /// Reports the sound sent to each member of the router named `router`, from its book.
    pub fn watch_spend(&self, router: &str, book: shruti_setu::SpendBook) {
        self.counts().spend_books.push((router.to_owned(), book));
    }

    /// One hearing of a recogniser: `outcome` is `answered` or the failure's name.
    pub fn heard(&self, recogniser: &str, outcome: &'static str, took: Duration) {
        let mut counts = lock(&self.counts);
        add(&mut counts.hearings, (recogniser.to_owned(), outcome), 1);
        counts
            .hearing
            .entry(recogniser.to_owned())
            .or_default()
            .observe(took);
    }

    /// One failure of the recogniser named `recogniser` (a router's member as well): counted
    /// by its reason and HTTP status, and logged on one line per recogniser and reason, the
    /// first at once and then at most one a minute with the count since the last. A key
    /// refused (`auth`) also raises an alert ([`crate::nadi`]) with each line. The hub's own
    /// failures (an empty clip, the budget spent) are counted but not logged.
    pub fn recogniser_failed(&self, recogniser: &str, failure: shruti_hear::HearFailure) {
        let key = (
            recogniser.to_owned(),
            failures::why_of(failure),
            failure.status(),
        );
        add(&mut lock(&self.counts).recogniser_failures, key, 1);
        if failures::is_hubs_own(failure) {
            return;
        }
        let due = lock(&self.failure_log).note(recogniser, failure, Instant::now());
        let Some(due) = due else {
            return;
        };
        due.log();
        if matches!(failure, shruti_hear::HearFailure::Auth { .. }) {
            self.nadi.recogniser_failing(&due);
        }
    }

    /// A record-path hearing of `recogniser` for `dictation` failed: the engine's
    /// `hearingFailed` fault that follows is counted under the failure's reason when it says
    /// more than the engine's own (`auth`, `quota`, `tls`, `rejected`).
    pub fn hearing_failed(
        &self,
        dictation: Option<&DictationId>,
        recogniser: &str,
        failure: shruti_hear::HearFailure,
    ) {
        let dictation = dictation.map_or("", DictationId::as_str);
        lock(&self.details).keep(dictation, recogniser, failure);
    }

    /// The counts, for rendering.
    pub(crate) fn counts(&self) -> MutexGuard<'_, Counts> {
        lock(&self.counts)
    }

    /// Counts one step.
    fn step(&self, dictation: &DictationId, settings: &Settings, step: &Step) {
        let mut counts = lock(&self.counts);
        counts.steps = counts.steps.saturating_add(1);
        for event in &step.events {
            self.event(&mut counts, dictation, (event.seq.0, &event.kind));
            self.losses(dictation, &event.kind);
        }
        let mut details = lock(&self.details);
        for failure in &step.failures {
            failure_counts(
                &mut counts,
                settings,
                failure,
                (&mut *details, dictation.as_str()),
            );
        }
        drop(details);
        for live in &step.live {
            let (flickered, emitted, rewritten) = self.churned(dictation, live);
            counts.live_updates = counts.live_updates.saturating_add(1);
            counts.live_flicker = counts.live_flicker.saturating_add(u64::from(flickered));
            self.nadi.live_words(dictation.as_str(), live.part.0);
            self.nadi.churn(emitted, rewritten);
        }
    }

    /// Counts one event.
    fn event(&self, counts: &mut Counts, dictation: &DictationId, (seq, kind): (u64, &EventKind)) {
        add(&mut counts.events, event_name(kind), 1);
        match kind {
            EventKind::Phrase(phrase) => {
                counts.phrases = counts.phrases.saturating_add(1);
                self.time_phrase(counts, dictation, (seq, phrase.part.0));
            }
            EventKind::NotHeard(not_heard) => {
                add(&mut counts.not_heard, reason_name(not_heard.reason), 1);
                self.time_phrase(counts, dictation, (seq, not_heard.part.0));
            }
            EventKind::Placed(_) => {
                counts.placements_taken = counts.placements_taken.saturating_add(1)
            }
            EventKind::Asked(_) => {
                counts.questions_asked = counts.questions_asked.saturating_add(1)
            }
            EventKind::Answered { .. } => {
                counts.questions_answered = counts.questions_answered.saturating_add(1);
            }
            EventKind::LeftNotPlaced { why } => add(&mut counts.left_not_placed, fault(*why), 1),
            EventKind::Started(_)
            | EventKind::Rebuilt { .. }
            | EventKind::Discarded { .. }
            | EventKind::Missing(_)
            | EventKind::LanguageSet { .. }
            | EventKind::FocusSet(_)
            | EventKind::Paused
            | EventKind::Unpaused
            | EventKind::Undone { .. }
            | EventKind::Edited { .. }
            | EventKind::Stopping { .. }
            | EventKind::Spoken { .. }
            | EventKind::Corrected { .. }
            | EventKind::NotCarriedOut(_)
            | EventKind::LateText { .. }
            | EventKind::PlaceAsked
            | EventKind::FieldAdded(_)
            | EventKind::Finished { .. } => {}
        }
    }

    /// The time from the part's cut to its phrase, when the cut was seen; the committer's ack of
    /// the event `seq` ends P3.
    fn time_phrase(&self, counts: &mut Counts, dictation: &DictationId, (seq, part): (u64, u32)) {
        let sent = lock(&self.memory).cuts.remove(&(dictation.clone(), part));
        if let Some(sent) = sent {
            counts.cut_to_phrase.observe(sent.elapsed());
            self.nadi
                .phrase_timed(dictation.as_str(), (seq, part), sent);
        }
    }

    /// Sound that never arrived (P6): a missing part, or gaps inside a heard or not-heard part.
    fn losses(&self, dictation: &DictationId, kind: &EventKind) {
        let (part, samples) = if let EventKind::Missing(missing) = kind {
            let to = missing.to.map_or(missing.from.0, |to| to.0);
            (missing.part.0, to.saturating_sub(missing.from.0))
        } else if let EventKind::Phrase(phrase) = kind
            && !phrase.gaps.is_empty()
        {
            (phrase.part.0, gap_samples(&phrase.gaps))
        } else if let EventKind::NotHeard(not_heard) = kind
            && !not_heard.gaps.is_empty()
        {
            (not_heard.part.0, gap_samples(&not_heard.gaps))
        } else {
            return;
        };
        self.nadi.missing(dictation.as_str(), part, samples);
    }

    /// Whether live words already shown for the part changed: the words shown before are not
    /// the start of the words shown now. Only hashes of words are kept.
    #[cfg(test)]
    fn flickered(&self, dictation: &DictationId, live: &LiveWords) -> bool {
        self.churned(dictation, live).0
    }

    /// Whether live words already shown for the part changed, the words shown now, and how many
    /// shown before were rewritten (not kept at the start of the words now).
    fn churned(&self, dictation: &DictationId, live: &LiveWords) -> (bool, u64, u64) {
        let words = live
            .settled
            .as_str()
            .split_whitespace()
            .chain(live.moving.as_str().split_whitespace())
            .map(|word| fnv1a(word.as_bytes()))
            .collect::<Vec<u64>>();
        let mut memory = lock(&self.memory);
        if memory.shown.len() >= REMEMBERED_MAX {
            memory.shown.clear();
        }
        let before = memory
            .shown
            .insert(dictation.clone(), (live.part.0, words.clone()));
        let emitted = u64::try_from(words.len()).unwrap_or(u64::MAX);
        let Some((_part, shown)) = before.filter(|(part, _shown)| *part == live.part.0) else {
            return (false, emitted, 0);
        };
        let kept = shown
            .iter()
            .zip(words.iter())
            .take_while(|(was, now)| was == now)
            .count();
        let rewritten = u64::try_from(shown.len().saturating_sub(kept)).unwrap_or(u64::MAX);
        (rewritten > 0, emitted, rewritten)
    }
}

impl Observe for Metrics {
    fn steps(&self, observed: &Observed<'_>) {
        for step in observed.steps {
            self.step(observed.dictation, observed.settings, step);
        }
        let had_events = observed.steps.iter().any(|step| !step.events.is_empty());
        let mut counts = lock(&self.counts);
        if !observed.journalled {
            counts.journal_failures = counts.journal_failures.saturating_add(1);
        } else if had_events {
            counts.journal_appends = counts.journal_appends.saturating_add(1);
        }
    }

    fn attached(&self, role: Role) {
        add(&mut lock(&self.counts).sessions, role.name(), 1);
    }

    fn detached(&self, role: Role) {
        let mut counts = lock(&self.counts);
        let sessions = counts.sessions.entry(role.name()).or_default();
        *sessions = sessions.saturating_sub(1);
    }

    fn too_slow(&self, role: Role) {
        add(&mut lock(&self.counts).too_slow, role.name(), 1);
    }
}

/// The samples of gaps.
fn gap_samples(gaps: &[Gap]) -> u64 {
    gaps.iter().fold(0_u64, |sum, gap| {
        sum.saturating_add(gap.to.0.saturating_sub(gap.from.0))
    })
}

/// Counts a fault of the world met during a step; a recogniser's `hearingFailed` is counted
/// under the reason kept for it in `details` for the dictation, when one was.
fn failure_counts(
    counts: &mut Counts,
    settings: &Settings,
    failure: &Failure,
    (details, dictation): (&mut Details, &str),
) {
    let name_of = |number: RecogniserNo| {
        settings
            .recogniser(number)
            .map_or_else(String::new, |recogniser| recogniser.name().to_owned())
    };
    match failure {
        Failure::HearingFailed {
            recogniser, why, ..
        } => {
            let name = name_of(*recogniser);
            let engine = text_of(&shruti_json::command::wish_failed_json(*why));
            let why = details.take(dictation, &name, &engine);
            add(
                &mut counts.recogniser_faults,
                (name, "hearingFailed", why),
                1,
            );
        }
        Failure::AnswerRefused {
            recogniser, why, ..
        } => {
            let why = text_of(&answer_fault_json(*why));
            add(
                &mut counts.recogniser_faults,
                (name_of(*recogniser), "answerRefused", why),
                1,
            );
        }
        Failure::HearingTimedOut { recogniser, .. } => {
            let key = (name_of(*recogniser), "timedOut", String::new());
            add(&mut counts.recogniser_faults, key, 1);
        }
        Failure::PlacementRefused { why } => add(&mut counts.placements_refused, fault(*why), 1),
        Failure::WordsNotCovered { count } => {
            counts.words_not_placed = counts.words_not_placed.saturating_add(u64::from(*count));
        }
        Failure::LiveFailed { .. } | Failure::PlacementFailed { .. } => {}
    }
}

/// The name of a placement fault.
fn fault(why: shruti_core::PlacementFault) -> String {
    text_of(&placement_fault_json(why))
}

/// A JSON string's text; a name of the core's, never spoken text.
fn text_of(value: &serde_json::Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// Adds to one count of a family.
fn add<Key: Ord>(family: &mut BTreeMap<Key, u64>, key: Key, by: u64) {
    let count = family.entry(key).or_default();
    *count = count.saturating_add(by);
}

/// The name of an event's kind, as `docs/javascript.md` writes it.
const fn event_name(kind: &EventKind) -> &'static str {
    match kind {
        EventKind::Started(_) => "started",
        EventKind::Rebuilt { .. } => "rebuilt",
        EventKind::Phrase(_) => "phrase",
        EventKind::NotHeard(_) => "notHeard",
        EventKind::Discarded { .. } => "discarded",
        EventKind::Missing(_) => "missing",
        EventKind::LanguageSet { .. } => "languageSet",
        EventKind::FocusSet(_) => "focusSet",
        EventKind::Paused => "paused",
        EventKind::Unpaused => "unpaused",
        EventKind::Undone { .. } => "undone",
        EventKind::Edited { .. } => "edited",
        EventKind::Placed(_) => "placed",
        EventKind::Asked(_) => "asked",
        EventKind::Answered { .. } => "answered",
        EventKind::Stopping { .. } => "stopping",
        EventKind::LeftNotPlaced { .. } => "leftNotPlaced",
        EventKind::Spoken { .. } => "spoken",
        EventKind::Corrected { .. } => "corrected",
        EventKind::NotCarriedOut(_) => "notCarriedOut",
        EventKind::LateText { .. } => "lateText",
        EventKind::PlaceAsked => "placeAsked",
        EventKind::FieldAdded(_) => "fieldAdded",
        EventKind::Finished { .. } => "finished",
    }
}

/// The name of why a part was not heard.
const fn reason_name(reason: NotHeardReason) -> &'static str {
    match reason {
        NotHeardReason::NoRecogniser => "noRecogniser",
        NotHeardReason::AllFailed => "allFailed",
        NotHeardReason::TooManyGaps => "tooManyGaps",
        NotHeardReason::TooShort => "tooShort",
        NotHeardReason::EmptyAnswer => "emptyAnswer",
        NotHeardReason::Unvoiced => "unvoiced",
    }
}

/// Locks counts or memory. Every change under these locks is one call on a map or a number.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shruti_core::{PartNo, Spoken};

    fn live(part: u32, settled: &str, moving: &str) -> LiveWords {
        LiveWords {
            part: PartNo(part),
            settled: Spoken::new(settled.to_owned()),
            moving: Spoken::new(moving.to_owned()),
        }
    }

    // covers: REQ-METRICS-001, REQ-METRICS-004
    #[test]
    fn a_step_moves_the_numbers_and_the_snapshot_holds_no_text() {
        let profile = shruti_server::contract::fixture::profile().unwrap();
        let settings = profile.settings().clone();
        let (mut dictation, first) =
            shruti_core::Dictation::start(settings.clone(), shruti_core::TimeMs(0));
        let metrics = Metrics::new();
        let id = DictationId::parse("d-1").unwrap();
        metrics.attached(Role::Speaker);
        observe(&metrics, &id, &settings, first);
        let focus = shruti_server::contract::fixture::focus_on_notes().into_command();
        observe(
            &metrics,
            &id,
            &settings,
            dictation.step(shruti_core::TimeMs(5), &focus),
        );
        let snapshot = metrics.snapshot(None);
        assert_eq!(snapshot.get("shruti_steps_total"), 2);
        assert_eq!(snapshot.get("shruti_events_total{kind=\"started\"}"), 1);
        assert_eq!(snapshot.get("shruti_journal_appends_total"), 2);
        assert_eq!(snapshot.get("shruti_sessions{role=\"speaker\"}"), 1);
        metrics.too_slow(Role::Viewer);
        let text = metrics.render(None);
        assert!(
            text.contains("shruti_sessions_too_slow_total{role=\"viewer\"} 1"),
            "{text}"
        );
        assert!(text.contains("# TYPE shruti_cut_to_phrase_ms histogram"));
    }

    // covers: REQ-FAIL-005
    #[test]
    #[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
    fn a_refused_key_is_counted_as_refused_auth_with_its_status() {
        use shruti_hear::HearFailure;
        let profile = shruti_server::contract::fixture::profile().unwrap();
        let settings = profile.settings().clone();
        let number = RecogniserNo(0);
        let name = settings.recogniser(number).unwrap().name().to_owned();
        let (_dictation, mut step) =
            shruti_core::Dictation::start(settings.clone(), shruti_core::TimeMs(0));
        let metrics = Metrics::new();
        let id = DictationId::parse("d-1").unwrap();
        let auth = HearFailure::Auth { status: Some(401) };
        // What the hub's recogniser does when a hearing fails: counted, logged, kept.
        metrics.recogniser_failed(&name, auth);
        metrics.heard(&name, outcome_of(auth), Duration::from_millis(5));
        metrics.hearing_failed(Some(&id), &name, auth);
        // What the engine then reports: the fault as it names it.
        step.failures.push(Failure::HearingFailed {
            part: PartNo(0),
            recogniser: number,
            why: shruti_core::WishFailed::Refused,
        });
        observe(&metrics, &id, &settings, step);
        let snapshot = metrics.snapshot(None);
        let hearing = format!("shruti_hearings_total{{recogniser=\"{name}\",outcome=\"refused\"}}");
        assert_eq!(snapshot.get(&hearing), 1);
        let fault = format!(
            "shruti_recogniser_faults_total{{recogniser=\"{name}\",\
             kind=\"hearingFailed\",why=\"auth\"}}"
        );
        assert_eq!(snapshot.get(&fault), 1);
        let failure = format!(
            "shruti_recogniser_failures_total{{recogniser=\"{name}\",why=\"auth\",status=\"401\"}}"
        );
        assert_eq!(snapshot.get(&failure), 1);
        // A connection refused stays unavailable, with no status.
        metrics.recogniser_failed(&name, HearFailure::Unavailable);
        let text = metrics.render(None);
        let unavailable = format!(
            "shruti_recogniser_failures_total{{recogniser=\"{name}\",why=\"unavailable\"}} 1"
        );
        assert!(text.contains(&unavailable), "{text}");
        assert!(
            text.contains("shruti_alerts_total{budget=\"recogniserAuth\"} 1"),
            "{text}"
        );
        let alerts = metrics.nadi().pull_alerts(None);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0]["why"], "auth");
        assert_eq!(alerts[0]["status"], 401);
        assert_eq!(alerts[0]["recogniser"], name.as_str());
    }

    fn observe(metrics: &Metrics, id: &DictationId, settings: &Settings, step: Step) {
        let observed = Observed::new(id, settings, std::slice::from_ref(&step), true);
        metrics.steps(&observed);
    }

    // covers: REQ-METRICS-003
    #[test]
    fn moving_words_that_change_after_being_shown_count_as_flicker() {
        let metrics = Metrics::new();
        let dictation = DictationId::parse("d-1").unwrap();
        assert!(!metrics.flickered(&dictation, &live(0, "", "valve")));
        assert!(!metrics.flickered(&dictation, &live(0, "valve", "two")));
        assert!(metrics.flickered(&dictation, &live(0, "valve", "to is")));
        assert!(!metrics.flickered(&dictation, &live(1, "", "closed")));
        assert!(!metrics.flickered(&dictation, &live(1, "closed", "")));
    }
}
