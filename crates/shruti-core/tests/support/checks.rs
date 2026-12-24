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
        }
        self.check_board(dictation);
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
            EventKind::Discarded { part } => self.ending(*part, "discarded"),
            EventKind::Missing(missing) => self.ending(missing.part, "missing"),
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

    /// Every part before `next_part` ended exactly once.
    pub fn check_all_ended(&self, next_part: u32) {
        assert_eq!(
            self.next_ending, next_part,
            "{}: not every part ended",
            self.label
        );
    }
}
