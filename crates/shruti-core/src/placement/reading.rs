//! The dictation read in spoken order: every live word of every phrase, with the words chosen in
//! answer to a question standing where the words they replace stood. A placer reads this instead
//! of working out the order itself.

use std::collections::BTreeMap;

use crate::base::units::PartNo;
use crate::model::words::Source;
use crate::placement::board::{Board, WordKey};
use crate::placement::sources::{SourceText, WordState};

/// The answers of each phrase by the position they stand at, in the order of their sources.
type AnswersAt<'a> = BTreeMap<(PartNo, u32), Vec<(Source, &'a SourceText)>>;

/// One phrase's live words, with its answers placed at their positions.
fn read_part(part: PartNo, text: &SourceText, answers: &AnswersAt<'_>, into: &mut Vec<WordKey>) {
    let source = Source::Part(part);
    for word in 0..=text.len() {
        for (answer, answer_text) in answers.get(&(part, word)).into_iter().flatten() {
            let live = (0..answer_text.len())
                .filter(|index| answer_text.state(*index) == Some(WordState::Live));
            into.extend(live.map(|index| (*answer, index)));
        }
        if text.state(word) == Some(WordState::Live) {
            into.push((source, word));
        }
    }
}

impl Board {
    /// Every live word, phrase by phrase in spoken order, answers in their place.
    ///
    /// Linear in the words: the answers are found once, by the phrase and the position they
    /// stand at, not looked for again at every word (REQ-PERF-001).
    #[must_use]
    pub fn reading(&self) -> Vec<WordKey> {
        let answers = self.answers_at();
        let mut words = Vec::new();
        for (source, text) in self.sources.iter() {
            if let Source::Part(part) = source {
                read_part(*part, text, &answers, &mut words);
            }
        }
        words
    }

    /// The reading of each of `parts`: the slice of `reading()` that belongs to that phrase,
    /// its answers in their place; empty for a part with no live word (REQ-PERF-002).
    #[must_use]
    pub fn reading_of(&self, parts: &[PartNo]) -> Vec<(PartNo, Vec<WordKey>)> {
        let answers = self.answers_at();
        let read = |part: &PartNo| {
            let mut words = Vec::new();
            if let Some(text) = self.sources.get(Source::Part(*part)) {
                read_part(*part, text, &answers, &mut words);
            }
            (*part, words)
        };
        parts.iter().map(read).collect()
    }

    /// The answers of each phrase by the position they stand at, in the order of their sources.
    fn answers_at(&self) -> AnswersAt<'_> {
        let mut answers: AnswersAt<'_> = BTreeMap::new();
        for (source, text) in self.sources.amendments() {
            if let (Some(part), Some(range)) = (text.answers, text.replaces) {
                answers
                    .entry((part, range.start))
                    .or_default()
                    .push((*source, text));
            }
        }
        answers
    }

    /// The stretch of sound the words of `spans` were said in, when their phrases have word times:
    /// from the first word's start to the last word's end. `None` when any word has no time.
    #[must_use]
    pub fn sound_of(
        &self,
        spans: &[crate::model::words::Span],
    ) -> Option<crate::model::phrase::Stretch> {
        let mut found: Option<crate::model::phrase::Stretch> = None;
        for span in spans {
            let times = &self.sources.get(span.source)?.times;
            for word in span.words.start..span.words.end {
                let time = *times.get(usize::try_from(word).ok()?)?;
                found = Some(found.map_or(time, |all| crate::model::phrase::Stretch {
                    from: all.from.min(time.from),
                    to: all.to.max(time.to),
                }));
            }
        }
        found
    }
}
