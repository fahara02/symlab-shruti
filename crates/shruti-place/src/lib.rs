//! # shruti-place
//!
//! Proposes where heard words belong. It never writes a word: every proposal is spans of heard
//! words, and the core checks it as a whole (guarantees 7 to 9). Two ways in:
//!
//! - **Rules, no model** ([`RulePlacer`]): spoken headings, the terms of each field, the cursor.
//! - **A model's values** ([`anchor`]): values a model copied from the dictation are found in the
//!   heard words and become spans; a value that is not there is dropped and counted.
//!
//! Fields are described by the host ([`DescriptionDraft`]) and checked against the dictation's
//! layout ([`Description::check`]). This file is the table of contents of the public API.

#![forbid(unsafe_code)]

mod anchor;
mod assemble;
mod describe;
mod route;
mod words;

pub use anchor::{Anchored, Value, anchor};
pub use describe::{
    Description, DescriptionDraft, DescriptionProblem, Field, FieldDescription, PHRASE_WORDS_MAX,
};
pub use words::{Word, free_words, sentences};

use std::collections::BTreeSet;

use shruti_core::{Board, Dictation, Proposal, QuestionKind, Source};

/// Places by rules: headings, terms and the cursor, in that order (see the `route` module).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulePlacer {
    description: Description,
}

impl RulePlacer {
    /// A placer for the described fields.
    #[must_use]
    pub fn new(description: Description) -> RulePlacer {
        RulePlacer { description }
    }

    /// A proposal for the whole dictation as it stands now.
    #[must_use]
    pub fn propose(&self, dictation: &Dictation) -> Proposal {
        let board = dictation.board();
        let words = free_words(board);
        let sentences = sentences(&words);
        let near_headings = near_heading_words(board);
        let context = route::RouteContext {
            description: &self.description,
            layout: dictation.settings().layout(),
            focus: &dictation.durable().focus,
            near_headings: &near_headings,
        };
        let routed = route::route(&sentences, context);
        assemble::assemble(&routed, board)
    }
}

/// Words of the open questions about a heading misheard.
fn near_heading_words(board: &Board) -> BTreeSet<(Source, u32)> {
    let asked = board.questions.values();
    let near = asked.filter(|question| question.kind == QuestionKind::NearHeading);
    near.flat_map(|question| {
        let source = Source::Part(question.part);
        (question.words.start..question.words.end).map(move |word| (source, word))
    })
    .collect()
}
