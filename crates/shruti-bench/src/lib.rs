//! # shruti-bench
//!
//! Measures recognisers on recorded test clips, so a host can choose which recogniser comes first
//! for each language. Each clip is a WAV file, what was said in it and its language; each
//! recogniser hears every clip of the languages it serves, and the bench counts, per recogniser
//! and language:
//!
//! - the word error rate: substitutions, deletions and insertions of an alignment of the words
//!   heard with the words said ([`align`], [`score`]);
//! - the decisive-word error rate on its own: edits that touch a decisive word of the language
//!   (sides, negations, numbers), and the decisive words dropped, counted apart, since a lost
//!   "not" is the worst error there is;
//! - the time a hearing took per second of sound, on average and at the 95th percentile;
//! - refusals, timeouts and other failures.
//!
//! Words are compared in the language's own form: lower case, without punctuation around them,
//! and equivalents joined (`shruti_core::Language::compared_form`).
//!
//! - [`manifest`]: the manifest as written (TOML or JSON), checked into a [`Bench`] of clips.
//! - [`entrants`]: the recognisers it names, started: `shruti-native` workers and
//!   `shruti-hear`'s HTTP recogniser. A host or a test may bring its own instead.
//! - [`run()`]: every entrant hears every clip, timed on an injected clock.
//! - [`report`]: the results as a plain table and as JSON, with an order per language.
//!
//! No sound and no text, said or heard, goes into a log or the report: the report holds counts,
//! times and clip names only.
//!
//! This file is the table of contents of the public API.

#![forbid(unsafe_code)]

pub mod align;
pub mod entrants;
pub mod manifest;
pub mod report;
mod run;
pub mod score;
pub mod wav;

use shruti_core::{
    FieldDraft, Language, LanguageDraft, LayoutDraft, RecogniserDraft, Settings, SettingsDraft,
    SettingsProblem,
};

pub use entrants::Entrant;
pub use manifest::{Bench, Clip, Manifest};
pub use report::{Hearing, Outcome, Report, Row};
pub use run::run;

/// Checks one language draft as the core checks it, and returns the checked language.
///
/// The core makes a `Language` only inside checked settings, so this checks the smallest
/// settings that hold the language: it, one recogniser and one plain field.
///
/// # Errors
///
/// The core's problems with the draft.
pub fn language(draft: &LanguageDraft) -> Result<Language, Vec<SettingsProblem>> {
    let settings = SettingsDraft {
        language: draft.code.clone(),
        languages: vec![draft.clone()],
        recognisers: vec![RecogniserDraft::new("bench")],
        layout: LayoutDraft {
            fields: vec![FieldDraft::plain("bench")],
        },
        live_words: false,
        ..SettingsDraft::default()
    };
    let settings = Settings::check(&settings)?;
    let missing = SettingsProblem::Unknown {
        what: "language",
        position: 0,
    };
    settings.language(&draft.code).cloned().ok_or(vec![missing])
}
