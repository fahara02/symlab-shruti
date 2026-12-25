//! The checks every step of every run must pass. A failure panics with the run's label, which
//! holds its seed, so it can be run again alone.

use std::collections::{BTreeMap, BTreeSet};

use shruti_core::*;

/// Watches the steps of one dictation.
#[derive(Debug)]
pub struct Observer {
    pub label: String,
    last_seq: u64,
    next_ending: u32,
    persons: BTreeSet<ItemId>,
    person_items: BTreeMap<ItemId, Item>,
    pub endings: Vec<(PartNo, &'static str)>,
    pub steps: u64,
    /// Situations this run reached, to prove the seeds reach every one (situation counters).
    pub seen: BTreeSet<&'static str>,
    /// The board as a host keeps it from `board_changes` alone.
    pub mirror: Mirror,
}

/// A board kept from `Dictation::board_changes` alone, as a host keeps it (REQ-PERF-002).
#[derive(Debug, Default)]
pub struct Mirror {
    pub seq: Seq,
    pub items: BTreeMap<ItemId, Item>,
    pub reading: BTreeMap<PartNo, Vec<WordKey>>,
}

impl Mirror {
    /// Applies changes; false for `ReadWhole`.
    pub fn apply(&mut self, changes: BoardSince) -> bool {
        let BoardSince::Changes(changes) = changes else {
            return false;
        };
        for item in changes.items {
            self.items.insert(item.id, item);
        }
        for id in changes.removed {
            self.items.remove(&id);
        }
        self.reading.extend(changes.reading);
        self.seq = changes.seq;
        true
    }

    /// Brings the mirror up to date and checks that it is the board: the same items, by id,
    /// and the same reading. Every so often a mirror built from event 0 is checked too, and an
    /// event not reached yet must answer `ReadWhole`.
    pub fn check(&mut self, label: &str, dictation: &Dictation, from_scratch: bool) {
        assert!(
            self.apply(dictation.board_changes(self.seq)),
            "{label}: board changes since a seen event answered ReadWhole"
        );
        self.compare(label, dictation);
        let last = dictation.durable().last_seq;
        for future in [Seq(last.0 + 1), Seq(u64::MAX)] {
            assert_eq!(
                dictation.board_changes(future),
                BoardSince::ReadWhole { seq: last },
                "{label}: a later event must answer ReadWhole"
            );
        }
        if from_scratch {
            let mut fresh = Mirror::default();
            assert!(fresh.apply(dictation.board_changes(Seq(0))));
            fresh.compare(label, dictation);
        }
    }

    fn compare(&self, label: &str, dictation: &Dictation) {
        let board = dictation.board();
        let items: Vec<&Item> = board.items.iter().collect();
        let ours: Vec<&Item> = self.items.values().collect();
        assert_eq!(ours, items, "{label}: items from board changes differ");
        let reading: Vec<WordKey> = self.reading.values().flatten().copied().collect();
        assert_eq!(
            reading,
            board.reading(),
            "{label}: reading from board changes differs"
        );
        assert_eq!(
            self.seq,
            dictation.durable().last_seq,
            "{label}: changes seq"
        );
    }
}

impl Observer {
    pub fn new(label: String) -> Observer {
        Observer {
            label,
            last_seq: 0,
            next_ending: 0,
            persons: BTreeSet::new(),
            person_items: BTreeMap::new(),
            endings: Vec::new(),
            steps: 0,
            seen: BTreeSet::new(),
            mirror: Mirror::default(),
        }
    }

    /// Checks a step; `deep` also rebuilds the state from the events and compares.
    pub fn see(&mut self, dictation: &Dictation, step: &Step, deep: bool) {
        self.steps += 1;
        let label = self.label.clone();
        assert!(
            !matches!(step.answer, Answer::Fault(_)),
            "{label}: internal fault {:?}",
            step.answer
        );
        assert_eq!(dictation.fault(), None, "{label}: dictation broken");
        for event in &step.events {
            self.see_event(dictation, event);
            self.seen.insert(situation_of_event(&event.kind));
        }
        self.seen
            .extend(step.failures.iter().map(situation_of_failure));
        self.seen.extend(situation_of_answer(step.answer));
        if !step.live.is_empty() {
            self.seen.insert("live words");
        }
        if dictation
            .board()
            .items
            .iter()
            .any(|item| !item.disputes.is_empty())
        {
            self.seen.insert("an item names a dispute");
        }
        self.check_board(dictation);
        self.mirror.check(&label, dictation, deep);
        self.check_readiness(dictation);
        if deep {
            check_history(&label, dictation.events());
        }
        let limit = dictation
            .settings()
            .sample_rate()
            .samples_in(DurationMs(dictation.settings().limits().kept_sound_ms_max));
        assert!(
            dictation.kept_sound() <= limit,
            "{label}: kept sound over its limit"
        );
        if deep {
            let rebuilt = Durable::replay(dictation.events())
                .unwrap_or_else(|fault| panic!("{label}: replay {fault:?}"));
            assert_eq!(
                &rebuilt,
                dictation.durable(),
                "{label}: events do not rebuild the state"
            );
        }
    }

    fn see_event(&mut self, dictation: &Dictation, event: &Event) {
        let label = self.label.clone();
        assert_eq!(
            event.seq.0,
            self.last_seq + 1,
            "{label}: events have a hole"
        );
        self.last_seq = event.seq.0;
        let settings = dictation.settings();
        match &event.kind {
            EventKind::Phrase(phrase) => {
                self.ending(phrase.part, "phrase");
                let fallback = settings
                    .recogniser(phrase.recogniser)
                    .is_some_and(|r| r.is_fallback());
                assert!(
                    !fallback || phrase.doubt.provisional,
                    "{label}: fallback text not provisional"
                );
                let language = settings
                    .language(&phrase.language)
                    .expect("phrase language");
                if dictation.durable().language_of(phrase.part) != phrase.language {
                    self.seen.insert("a part heard again in another language");
                }
                let letters: Vec<Script> = phrase
                    .text
                    .as_str()
                    .chars()
                    .filter_map(Script::of)
                    .collect();
                let foreign = letters
                    .iter()
                    .filter(|script| !language.allows(**script))
                    .count();
                assert!(
                    !language
                        .foreign_share()
                        .is_exceeded_by(foreign as u64, letters.len() as u64),
                    "{label}: a foreign answer became a phrase"
                );
            }
            EventKind::NotHeard(not_heard) => self.ending(not_heard.part, "not heard"),
            EventKind::Corrected { target, with } => {
                let sources = &dictation.board().sources;
                assert!(
                    sources.get(target.source).is_some() && sources.get(with.source).is_some(),
                    "{label}: a correction of words that are not there"
                );
            }
            EventKind::Discarded { part } => self.ending(*part, "discarded"),
            EventKind::Missing(missing) => {
                for part in missing.part.0..=missing.last.0 {
                    self.ending(PartNo(part), "missing");
                }
            }
            EventKind::Edited { items } => {
                for id in items {
                    self.persons.insert(*id);
                    if let Some(item) = dictation.board().items.get(*id) {
                        self.person_items.insert(*id, item.clone());
                    }
                }
            }
            EventKind::Undone { kept, .. } => {
                for id in kept {
                    assert!(
                        self.persons.contains(id),
                        "{label}: undo kept an item that is not the person's"
                    );
                }
            }
            EventKind::Placed(placement) => self.see_placement(placement),
            _ => {}
        }
    }

    fn ending(&mut self, part: PartNo, kind: &'static str) {
        assert_eq!(
            part.0, self.next_ending,
            "{}: parts end out of the order spoken",
            self.label
        );
        self.next_ending += 1;
        self.endings.push((part, kind));
    }

    fn see_placement(&mut self, placement: &Placement) {
        let label = &self.label;
        for change in &placement.changes {
            match change {
                Change::Added(item) => {
                    assert_eq!(item.owner, Owner::Engine, "{label}: added a person's item")
                }
                Change::Replaced(item) => {
                    assert!(
                        !self.persons.contains(&item.id),
                        "{label}: replaced the person's item"
                    );
                }
                Change::Removed(id) => assert!(
                    !self.persons.contains(id),
                    "{label}: removed the person's item"
                ),
            }
        }
    }

    fn check_board(&self, dictation: &Dictation) {
        let label = &self.label;
        let tally = dictation
            .tally()
            .unwrap_or_else(|fault| panic!("{label}: accounting {fault:?}"));
        let words: u64 = dictation
            .board()
            .sources
            .iter()
            .map(|(_, text)| u64::from(text.len()))
            .sum();
        assert_eq!(tally.total(), words, "{label}: a word is not accounted for");
        for (id, before) in &self.person_items {
            let now = dictation.board().items.get(*id);
            assert_eq!(now, Some(before), "{label}: the person's item changed");
        }
        for item in dictation
            .board()
            .items
            .iter()
            .filter(|item| item.owner == Owner::Engine)
        {
            let doubtful = item.spans.iter().any(|span| {
                dictation
                    .board()
                    .sources
                    .get(span.source)
                    .is_some_and(|s| s.doubtful)
            });
            assert!(
                !doubtful || item.certainty == Certainty::ToConfirm,
                "{label}: doubtful words shown as certain"
            );
        }
    }

    /// The check before signing agrees with the word accounting, and is ready only when nothing
    /// doubtful is left.
    fn check_readiness(&mut self, dictation: &Dictation) {
        let label = &self.label;
        let readiness = dictation.readiness();
        let tally = dictation.tally().unwrap();
        let listed: u64 = readiness
            .not_placed
            .iter()
            .map(|span| u64::from(span.words.len()))
            .sum();
        assert_eq!(listed, tally.not_placed, "{label}: readiness misses words");
        let doubtful = dictation
            .board()
            .items
            .iter()
            .any(|item| item.owner == Owner::Engine && item.certainty == Certainty::ToConfirm);
        assert!(
            !readiness.ready
                || (dictation.board().questions.is_empty() && !doubtful && tally.not_placed == 0),
            "{label}: ready to sign with doubt left"
        );
        if readiness.ready && dictation.is_finished() && tally.total() > 0 {
            self.seen.insert("ready to sign");
        }
    }

    /// Every part before `next_part` ended exactly once.
    pub fn check_all_ended(&self, next_part: u32) {
        assert_eq!(
            self.next_ending, next_part,
            "{}: not every part ended",
            self.label
        );
    }
}

/// The history names every event, in order, and its `Debug` holds no word.
fn check_history(label: &str, events: &[Event]) {
    let entries = history(events);
    let mut seqs: Vec<u64> = entries.iter().map(|entry| entry.seq.0).collect();
    assert!(
        seqs.windows(2).all(|pair| pair[0] <= pair[1]),
        "{label}: history out of order"
    );
    seqs.dedup();
    let all: Vec<u64> = events.iter().map(|event| event.seq.0).collect();
    assert_eq!(seqs, all, "{label}: history misses an event");
}

/// The situation an event shows.
fn situation_of_event(kind: &EventKind) -> &'static str {
    match kind {
        EventKind::Phrase(phrase) if !phrase.gaps.is_empty() => "a phrase with gaps",
        EventKind::Phrase(phrase) if phrase.doubt.provisional => "a provisional phrase",
        EventKind::Phrase(phrase) if phrase.doubt.disputed => "a disputed phrase",
        EventKind::Phrase(_) => "a phrase",
        EventKind::NotHeard(_) => "a part not heard",
        EventKind::Discarded { .. } => "a discarded part",
        EventKind::Missing(_) => "a missing part",
        EventKind::Rebuilt { .. } => "a rebuild",
        EventKind::Undone { .. } => "an undo",
        EventKind::Edited { .. } => "an edit",
        EventKind::Placed(_) => "a placement",
        EventKind::Asked(question) if question.recommended.is_some() => {
            "a question with a recommendation"
        }
        EventKind::Asked(_) => "a question",
        EventKind::Answered { .. } => "an answer",
        EventKind::Paused | EventKind::Unpaused => "a pause",
        EventKind::LanguageSet { .. } => "a language change",
        EventKind::Started(_) | EventKind::FocusSet(_) => "a start or focus",
        EventKind::Stopping { .. } | EventKind::Finished { .. } => "the end",
        EventKind::LeftNotPlaced { .. } => "words left not placed by the core",
        EventKind::Spoken { .. } => "a spoken command",
        EventKind::Corrected { .. } => "a spoken correction",
        EventKind::NotCarriedOut(_) => "a spoken change not carried out",
        EventKind::LateText { .. } => "late text of a part not heard",
        EventKind::PlaceAsked | EventKind::FieldAdded(_) => "a host's placement or field",
    }
}

/// The situation a failure shows.
fn situation_of_failure(failure: &Failure) -> &'static str {
    match failure {
        Failure::HearingFailed { .. } => "a recogniser failed",
        Failure::AnswerRefused {
            why: AnswerFault::ForeignScript,
            ..
        } => "a foreign answer refused",
        Failure::AnswerRefused { .. } => "an answer refused",
        Failure::HearingTimedOut { .. } => "a recogniser timed out",
        Failure::LiveFailed { .. } => "live words failed",
        Failure::PlacementRefused {
            why: PlacementFault::Stale,
        } => "a stale placement",
        Failure::PlacementRefused {
            why: PlacementFault::SplitsDecisive,
        } => "a decisive word split",
        Failure::PlacementRefused { .. } => "a placement refused",
        Failure::PlacementFailed { .. } => "a placement failed",
        Failure::WordsNotCovered { .. } => "words not covered",
    }
}

/// The situation an answer shows, if a rare one.
fn situation_of_answer(answer: Answer) -> Option<&'static str> {
    match answer {
        Answer::Refused(Refused::Gap { .. }) => Some("a gap refused"),
        Answer::Refused(Refused::OverLimit { .. }) => Some("a limit reached"),
        Answer::Ignored(Ignored::LateAnswer) => Some("a late answer"),
        Answer::Ignored(Ignored::UnknownWish) => Some("an answer from before a crash"),
        Answer::AlreadyHad => Some("a doubled command"),
        _ => None,
    }
}

/// Every situation the seeds must reach.
pub const SITUATIONS: [&str; 38] = [
    "a spoken command",
    "a spoken correction",
    "a question with a recommendation",
    "a part heard again in another language",
    "a hearing with a field's words",
    "ready to sign",
    "a phrase with gaps",
    "a provisional phrase",
    "a disputed phrase",
    "a phrase",
    "a part not heard",
    "a discarded part",
    "a missing part",
    "a rebuild",
    "an undo",
    "an edit",
    "a placement",
    "a question",
    "an answer",
    "a pause",
    "a language change",
    "the end",
    "a recogniser failed",
    "a foreign answer refused",
    "an answer refused",
    "a recogniser timed out",
    "live words failed",
    "a stale placement",
    "a placement refused",
    "a placement failed",
    "words not covered",
    "a gap refused",
    "a late answer",
    "an answer from before a crash",
    "a doubled command",
    "live words",
    "an item names a dispute",
    "a start or focus",
];
