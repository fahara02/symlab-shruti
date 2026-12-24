//! A language: its code, the scripts its answers may use, its word list and its decisive words.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::base::units::Permille;
use crate::encoding::writer::{Encode, Encoder};
use crate::model::defaults::{FOREIGN_SHARE_PERMILLE, NAME_CHARS_MAX, WORD_LIST_MAX};
use crate::model::problem::SettingsProblem;
use crate::model::script::Script;

/// A language as the host writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LanguageDraft {
    /// The code, such as `"en"` or `"bn"`.
    pub code: String,
    /// Scripts an answer in this language may be written in.
    pub scripts: Vec<Script>,
    /// Words recognisers should expect. They belong to this language only.
    pub words: Vec<String>,
    /// Words whose change alters the meaning: sides, negations, units. Compared in lower case.
    pub decisive: Vec<String>,
    /// Whether every word holding a digit is decisive.
    pub digits_are_decisive: bool,
    /// Share of foreign letters above which an answer is refused, in thousandths.
    pub foreign_share_permille: u16,
}

impl LanguageDraft {
    /// A language with a code and scripts and the default share of foreign letters.
    #[must_use]
    pub fn new(code: &str, scripts: &[Script]) -> LanguageDraft {
        LanguageDraft {
            code: code.to_owned(),
            scripts: scripts.to_vec(),
            digits_are_decisive: true,
            foreign_share_permille: u16::try_from(FOREIGN_SHARE_PERMILLE.default).unwrap_or(0),
            ..LanguageDraft::default()
        }
    }
}

/// A checked language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    code: String,
    scripts: BTreeSet<Script>,
    words: Arc<[String]>,
    decisive: BTreeSet<String>,
    digits_are_decisive: bool,
    foreign_share: Permille,
}

impl Language {
    /// Checks one language; problems go into `problems`.
    pub(crate) fn check(draft: &LanguageDraft, problems: &mut Vec<SettingsProblem>) -> Language {
        if !name_is_valid(&draft.code) {
            problems.push(SettingsProblem::BadName {
                what: "language code",
            });
        }
        if draft.scripts.is_empty() {
            problems.push(SettingsProblem::Missing {
                what: "scripts of a language",
            });
        }
        check_list_length("word list", draft.words.len(), problems);
        check_list_length("decisive words", draft.decisive.len(), problems);
        let foreign_share = Permille::new(draft.foreign_share_permille).unwrap_or_default();
        if !FOREIGN_SHARE_PERMILLE.allows(u64::from(draft.foreign_share_permille)) {
            let value = u64::from(draft.foreign_share_permille);
            problems.push(SettingsProblem::OutOfRange {
                name: FOREIGN_SHARE_PERMILLE.name,
                value,
            });
        }
        Language {
            code: draft.code.clone(),
            scripts: draft.scripts.iter().copied().collect(),
            words: draft.words.clone().into(),
            decisive: draft
                .decisive
                .iter()
                .map(|word| normal_form(word))
                .collect(),
            digits_are_decisive: draft.digits_are_decisive,
            foreign_share,
        }
    }

    /// The language's code.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// True when answers may use this script.
    #[must_use]
    pub fn allows(&self, script: Script) -> bool {
        self.scripts.contains(&script)
    }

    /// The word list, shared with every wish that carries it.
    #[must_use]
    pub fn words(&self) -> Arc<[String]> {
        Arc::clone(&self.words)
    }

    /// The largest share of foreign letters an answer may have.
    #[must_use]
    pub fn foreign_share(&self) -> Permille {
        self.foreign_share
    }

    /// True when a change of this word changes the meaning.
    #[must_use]
    pub fn is_decisive(&self, word: &str) -> bool {
        let has_digit = word.chars().any(|letter| letter.is_numeric());
        (self.digits_are_decisive && has_digit) || self.decisive.contains(&normal_form(word))
    }
}

/// A word in lower case without the punctuation around it, for comparing two hearings.
#[must_use]
pub fn normal_form(word: &str) -> String {
    word.trim_matches(|letter: char| !letter.is_alphanumeric())
        .to_lowercase()
}

/// True when a host's name or id is neither empty nor too long.
pub(crate) fn name_is_valid(name: &str) -> bool {
    let length = u64::try_from(name.chars().count()).unwrap_or(u64::MAX);
    length > 0 && length <= NAME_CHARS_MAX.default
}

/// Reports a list longer than a word list may be.
fn check_list_length(what: &'static str, length: usize, problems: &mut Vec<SettingsProblem>) {
    let length = u64::try_from(length).unwrap_or(u64::MAX);
    if length > WORD_LIST_MAX.default {
        problems.push(SettingsProblem::TooMany {
            what,
            max: WORD_LIST_MAX.default,
        });
    }
}

impl Encode for Language {
    fn encode(&self, out: &mut Encoder) {
        out.text(&self.code);
        out.list(&self.scripts.iter().copied().collect::<Vec<_>>());
        out.list(&self.words);
        out.list(&self.decisive.iter().cloned().collect::<Vec<_>>());
        out.bool(self.digits_are_decisive);
        self.foreign_share.encode(out);
    }
}
