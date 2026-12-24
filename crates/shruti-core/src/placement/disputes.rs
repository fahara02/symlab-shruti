//! Which open questions an item touches. An item touches a question when, in the question's
//! phrase, it holds one of the disputed words, stands directly beside them, or jumps over them;
//! for words only the second hearing had, when it stands beside or around their place. Such an
//! item must say so, and is shown to confirm while the question is open, so no field can read
//! "there is water" for a disputed "there is no water" without saying it (guarantee 10).

use crate::base::units::QuestionId;
use crate::model::words::{Source, Span};
use crate::placement::board::Board;

impl Board {
    /// The open questions the words of `spans` touch, in order of their ids.
    #[must_use]
    pub fn disputes_of(&self, spans: &[Span]) -> Vec<QuestionId> {
        self.questions
            .values()
            .filter(|question| {
                let source = Source::Part(question.part);
                let zone_start = question.words.start.saturating_sub(1);
                let zone_end = question.words.end.saturating_add(1);
                envelope(spans, source)
                    .is_some_and(|(low, high)| low < zone_end && high > zone_start)
            })
            .map(|question| question.id)
            .collect()
    }
}

/// The first and the after-last word the spans hold in one source.
fn envelope(spans: &[Span], source: Source) -> Option<(u32, u32)> {
    let in_source = spans
        .iter()
        .filter(|span| span.source == source && !span.words.is_empty());
    in_source.fold(None, |found, span| {
        let (low, high) = found.unwrap_or((span.words.start, span.words.end));
        Some((low.min(span.words.start), high.max(span.words.end)))
    })
}
