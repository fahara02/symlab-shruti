//! The dictation read in spoken order: every live word of every phrase, with the words chosen in
//! answer to a question standing where the words they replace stood. A placer reads this instead
//! of working out the order itself.

use crate::model::words::Source;
use crate::placement::board::{Board, WordKey};
use crate::placement::sources::WordState;

impl Board {
    /// Every live word, phrase by phrase in spoken order, answers in their place.
    #[must_use]
    pub fn reading(&self) -> Vec<WordKey> {
        let mut words = Vec::new();
        let parts = self.sources.iter().filter_map(|(source, _)| match source {
            Source::Part(part) => Some(*part),
            Source::Amendment(_) => None,
        });
        for part in parts {
            self.read_part(part, &mut words);
        }
        words
    }

    /// One phrase's live words, with its answers placed at their positions.
    fn read_part(&self, part: crate::base::units::PartNo, into: &mut Vec<WordKey>) {
        let source = Source::Part(part);
        let Some(text) = self.sources.get(source) else {
            return;
        };
        for word in 0..=text.len() {
            self.read_answers_at(part, word, into);
            if text.state(word) == Some(WordState::Live) {
                into.push((source, word));
            }
        }
    }

    /// The live words of the answers that stand at position `word` of a phrase.
    fn read_answers_at(
        &self,
        part: crate::base::units::PartNo,
        word: u32,
        into: &mut Vec<WordKey>,
    ) {
        let answers = self.sources.iter().filter(|(_, text)| {
            text.answers == Some(part) && text.replaces.is_some_and(|range| range.start == word)
        });
        for (source, text) in answers {
            let live = (0..text.len()).filter(|index| text.state(*index) == Some(WordState::Live));
            into.extend(live.map(|index| (*source, index)));
        }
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
