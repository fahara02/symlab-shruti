//! A recogniser as the settings name it: the core knows its place in the order, its languages,
//! its time budget and whether its text counts as provisional. How it hears is not the core's.

use crate::base::units::DurationMs;
use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};
use crate::model::defaults::{ANSWER_BUDGET_MS, SHORTEST_MS};
use crate::model::language::name_is_valid;
use crate::model::problem::SettingsProblem;

/// A recogniser as the host writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecogniserDraft {
    /// The host's name for it; only the host gives it meaning.
    pub name: String,
    /// Language codes it serves; empty means all.
    pub languages: Vec<String>,
    /// Time it has to answer; `None` means the default.
    pub answer_budget_ms: Option<u64>,
    /// Its text is a fallback's: shown as provisional.
    pub fallback: bool,
    /// The shortest part it is sent, in milliseconds; 0 means none. A part shorter than this
    /// goes to the next recogniser in the order, and when none takes it, it ends unheard: as
    /// silence when no voice was heard in it, else as not understood (`NotHeardReason::TooShort`).
    pub shortest_ms: u64,
}

impl RecogniserDraft {
    /// A recogniser for all languages with the default budget.
    #[must_use]
    pub fn new(name: &str) -> RecogniserDraft {
        RecogniserDraft {
            name: name.to_owned(),
            ..RecogniserDraft::default()
        }
    }
}

/// A checked recogniser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recogniser {
    name: String,
    languages: Vec<String>,
    answer_budget: DurationMs,
    fallback: bool,
    shortest: DurationMs,
}

impl Recogniser {
    /// Checks one recogniser; problems go into `problems`.
    pub(crate) fn check(
        draft: &RecogniserDraft,
        problems: &mut Vec<SettingsProblem>,
    ) -> Recogniser {
        if !name_is_valid(&draft.name) {
            problems.push(SettingsProblem::BadName {
                what: "recogniser name",
            });
        }
        let budget = draft.answer_budget_ms.unwrap_or(ANSWER_BUDGET_MS.default);
        if !ANSWER_BUDGET_MS.allows(budget) {
            problems.push(SettingsProblem::OutOfRange {
                name: ANSWER_BUDGET_MS.name,
                value: budget,
            });
        }
        if !SHORTEST_MS.allows(draft.shortest_ms) {
            problems.push(SettingsProblem::OutOfRange {
                name: SHORTEST_MS.name,
                value: draft.shortest_ms,
            });
        }
        Recogniser {
            name: draft.name.clone(),
            languages: draft.languages.clone(),
            answer_budget: DurationMs(budget),
            fallback: draft.fallback,
            shortest: DurationMs(draft.shortest_ms),
        }
    }

    /// The shortest part it is sent; 0 means none.
    #[must_use]
    pub fn shortest(&self) -> DurationMs {
        self.shortest
    }

    /// True when a part this long may be sent to it.
    #[must_use]
    pub fn takes(&self, part: DurationMs) -> bool {
        part >= self.shortest
    }

    /// The host's name for it.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// True when it serves the language with this code.
    #[must_use]
    pub fn serves(&self, code: &str) -> bool {
        self.languages.is_empty() || self.languages.iter().any(|served| served == code)
    }

    /// The codes of the languages it names.
    #[must_use]
    pub fn language_codes(&self) -> &[String] {
        &self.languages
    }

    /// Time it has to answer.
    #[must_use]
    pub fn answer_budget(&self) -> DurationMs {
        self.answer_budget
    }

    /// True when its text is a fallback's.
    #[must_use]
    pub fn is_fallback(&self) -> bool {
        self.fallback
    }
}

impl Encode for Recogniser {
    fn encode(&self, out: &mut Encoder) {
        out.text(&self.name);
        out.list(&self.languages);
        self.answer_budget.encode(out);
        out.bool(self.fallback);
        self.shortest.encode(out);
    }
}

impl Recogniser {
    /// Reads a recogniser as `encode` wrote it, without checking it: see `recheck`.
    pub(crate) fn decoded(input: &mut Decoder<'_>) -> Result<Recogniser, DecodeError> {
        Ok(Recogniser {
            name: input.text()?,
            languages: input.list()?,
            answer_budget: DurationMs::decode(input)?,
            fallback: input.bool()?,
            shortest: DurationMs::decode(input)?,
        })
    }

    /// Runs the check again on a recogniser read back from bytes.
    pub(crate) fn recheck(&self, problems: &mut Vec<SettingsProblem>) {
        let draft = RecogniserDraft {
            name: self.name.clone(),
            languages: self.languages.clone(),
            answer_budget_ms: Some(self.answer_budget.0),
            fallback: self.fallback,
            shortest_ms: self.shortest.0,
        };
        let _same = Recogniser::check(&draft, problems);
    }
}
