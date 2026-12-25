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

use shruti_core::{Board, Certainty, Dictation, Place, Proposal, QuestionKind, Source, Spoken};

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
        let near_headings = near_heading_words(board);
        let text_commands = text_command_words(dictation);
        let cut = words::sentences_by_grammar(dictation, &words, &text_commands);
        let sentences: Vec<&[Word]> = cut.iter().map(|(sentence, _)| *sentence).collect();
        let context = route::RouteContext {
            description: &self.description,
            layout: dictation.settings().layout(),
            focus: &dictation.durable().focus,
            near_headings: &near_headings,
            text_commands: &text_commands,
        };
        let mut routed = route::route(&sentences, context);
        for (sentence, (_, unsure)) in routed.iter_mut().zip(&cut) {
            if *unsure && sentence.place != Place::Instruction {
                sentence.certainty = Certainty::ToConfirm;
            }
        }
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

/// Words of phrases that are, as a whole, text commands of their language ("new line").
fn text_command_words(dictation: &Dictation) -> BTreeSet<(Source, u32)> {
    let settings = dictation.settings();
    let sources = dictation.board().sources.iter();
    let commands = sources.filter(|(source, text)| {
        let words: Vec<&str> = text.words.iter().map(Spoken::as_str).collect();
        let language = settings.language(&text.language);
        let command = language.and_then(|language| language.command(&words.join(" ")));
        matches!(source, Source::Part(_)) && command.is_some_and(|c| c.text_rule().is_some())
    });
    commands
        .flat_map(|(source, text)| (0..text.len()).map(move |word| (*source, word)))
        .collect()
}
