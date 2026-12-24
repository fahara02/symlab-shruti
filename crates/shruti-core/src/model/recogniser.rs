//! A recogniser as the settings name it: the core knows its place in the order, its languages,
//! its time budget and whether its text counts as provisional. How it hears is not the core's.

use crate::base::units::DurationMs;
use crate::encoding::writer::{Encode, Encoder};
use crate::model::defaults::ANSWER_BUDGET_MS;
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
        Recogniser {
            name: draft.name.clone(),
            languages: draft.languages.clone(),
            answer_budget: DurationMs(budget),
            fallback: draft.fallback,
        }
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
    }
}
