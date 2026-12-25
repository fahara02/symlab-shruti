//! A language: its code, the scripts its answers may use, its word list and its decisive words.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::base::units::Permille;
use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};
use crate::model::defaults::{
    Bound, FOREIGN_SHARE_PERMILLE, NAME_CHARS_MAX, NEAR_HEADING_PERMILLE, WORD_LIST_MAX,
};
use crate::model::form::{CommandPattern, VoiceCommand};
use crate::model::grammar::GrammarDraft;
use crate::model::pattern::{CheckedPattern, Matched, match_patterns};
use crate::model::problem::SettingsProblem;
use crate::model::script::{Script, is_mark};

mod more;

use more::More;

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
    /// Phrases recognisers are known to write over silence or noise, such as "thank you for
    /// watching". An answer that is nothing but one of them is refused.
    pub phantoms: Vec<String>,
    /// Number words and their values, for the rule that writes spoken numbers as digits:
    /// units and teens (`("eighteen", 18)`), tens (`("twenty", 20)`), and scales (`("hundred",
    /// 100)`, `("thousand", 1000)`), which multiply what stands before them.
    pub number_words: Vec<(String, u64)>,
    /// Words that may stand inside a spoken number and add nothing, such as "and".
    pub number_joiners: Vec<String>,
    /// Words that start the decimal part of a spoken number, such as "point": the digit words
    /// after it are written one by one ("twelve point five" as "12.5").
    pub decimal_points: Vec<String>,
    /// Unit words and how a unit is written, for the rule that writes units: `("millimetres",
    /// "mm")`.
    pub units: Vec<(String, String)>,
    /// Phrases that are commands when said as a phrase of their own, such as
    /// `("scratch that", VoiceCommand::UndoLast)`.
    pub commands: Vec<(String, VoiceCommand)>,
    /// Commands with heard words in them, such as "no, <word>", "change <a> to <b>" and "go to
    /// <name>"; the first that a whole phrase fits, in this order, is the command.
    pub patterns: Vec<CommandPattern>,
    /// Groups of words that mean the same when two hearings are compared, such as
    /// `["18", "eighteen"]` or `["l", "left"]`: a difference within a group raises no question.
    pub equivalents: Vec<Vec<String>>,
    /// How far a phrase said alone may be from a field's spoken name in this language and still
    /// be asked about as that heading misheard, in edits per thousand letters; 0 never asks.
    /// `LanguageDraft::new` sets `defaults::NEAR_HEADING_PERMILLE`.
    pub near_heading_permille: u16,
    /// Fixed commands that also act at the end of a phrase, when they are a sentence of their
    /// own or stand after a pause in the word times: "Twelve millimetres. Scratch that." Each
    /// command is switched on by itself; none is by default. A command that moves the cursor
    /// cannot be one.
    pub trailing_commands: Vec<VoiceCommand>,
    /// The zero of the digits phrases are written in, such as `'০'`: every decimal digit a
    /// recogniser writes, and the digits of the number rule, are written in its script. `None`
    /// (the default): digits stay as heard, and the number rule writes ASCII digits.
    pub digit_zero: Option<char>,
    /// "scratch that" takes back only the last sentence of a phrase (back to a sentence end or a
    /// pause in the word times), not the whole phrase; a phrase of one sentence still goes as a
    /// whole. False (the default): the whole phrase, as in 0.1.0.
    pub undo_last_sentence: bool,
    /// Longer words that hold a decisive word, such as "rightward", "left-to-right" or
    /// "ডানদিকটা": a spoken change near one is not carried out, since it could mean a part of
    /// it (`NotCarriedOut::HiddenInLongerWord`). Compared in lower case; none by default.
    pub hidden_decisive: Vec<String>,
    /// Phrases of agreement, such as "that's right": "no, that's right" agrees, and is never a
    /// change. `None` (the default): the language's own defaults, for English "that's right",
    /// "that is right" and "correct", for other languages none.
    pub agreements: Option<Vec<String>>,
    /// The closed word classes and head direction that tell where a sentence may end and
    /// begin (see `GrammarDraft`). Empty (the default): the grammar shipped for the code, for
    /// `en`, `bn` and `es`; none for other codes.
    pub grammar: GrammarDraft,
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
            near_heading_permille: u16::try_from(NEAR_HEADING_PERMILLE.default).unwrap_or(0),
            ..LanguageDraft::default()
        }
    }
}

/// A checked language.
#[derive(Clone, PartialEq, Eq)]
pub struct Language {
    code: String,
    scripts: BTreeSet<Script>,
    words: Arc<[String]>,
    decisive: BTreeSet<String>,
    digits_are_decisive: bool,
    foreign_share: Permille,
    same: BTreeMap<String, String>,
    phantoms: BTreeSet<String>,
    numbers: BTreeMap<String, u64>,
    joiners: BTreeSet<String>,
    points: BTreeSet<String>,
    units: BTreeMap<String, String>,
    commands: BTreeMap<String, VoiceCommand>,
    patterns: Vec<CheckedPattern>,
    near_heading: Permille,
    more: More,
}

impl Language {
    /// Checks one language; problems go into `problems`.
    pub(crate) fn check(draft: &LanguageDraft, problems: &mut Vec<SettingsProblem>) -> Language {
        check_draft(draft, problems);
        let normal = |words: &[String]| words.iter().map(|word| normal_form(word)).collect();
        let mut language = Language {
            code: draft.code.clone(),
            scripts: draft.scripts.iter().copied().collect(),
            words: draft.words.clone().into(),
            decisive: normal(&draft.decisive),
            digits_are_decisive: draft.digits_are_decisive,
            foreign_share: Permille::new(draft.foreign_share_permille).unwrap_or_default(),
            same: BTreeMap::new(),
            phantoms: draft
                .phantoms
                .iter()
                .map(|phrase| normal_phrase(phrase))
                .collect(),
            numbers: draft
                .number_words
                .iter()
                .map(|(word, value)| (normal_form(word), *value))
                .collect(),
            joiners: normal(&draft.number_joiners),
            points: normal(&draft.decimal_points),
            commands: draft
                .commands
                .iter()
                .map(|(phrase, command)| (normal_phrase(phrase), *command))
                .collect(),
            patterns: draft.patterns.iter().map(CheckedPattern::of).collect(),
            near_heading: Permille::new(draft.near_heading_permille).unwrap_or_default(),
            units: draft
                .units
                .iter()
                .map(|(word, written)| (normal_form(word), written.clone()))
                .collect(),
            more: More::of(draft, problems),
        };
        language.finish(draft, problems);
        language
    }

    /// The equivalents in their compared forms, the derived forms, and the checks that need them.
    fn finish(&mut self, draft: &LanguageDraft, problems: &mut Vec<SettingsProblem>) {
        self.same = equivalence_map(&draft.equivalents, |word| self.base_form(word));
        self.derive();
        self.check_equivalents(&draft.equivalents, problems);
        self.more.check(problems);
    }

    /// Equivalents may join forms of one word, never two words that differ in meaning: a group
    /// holds at most one decisive word, so "15" and "50", or "left" and "right", stay apart.
    fn check_equivalents(&self, _groups: &[Vec<String>], problems: &mut Vec<SettingsProblem>) {
        // Judged by where words end up, across all groups: two groups that share a word join, so
        // [f, left] and [f, right] would make "left" equal "right".
        let mut decisive_by_form: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (word, form) in &self.same {
            if self.is_listed_decisive(word) {
                let _new = decisive_by_form
                    .entry(form.as_str())
                    .or_default()
                    .insert(word.as_str());
            }
        }
        let joined = |words: &BTreeSet<&str>| words.len() > 1;
        if decisive_by_form.values().any(joined) {
            let rule = "an equivalence group holds at most one decisive word";
            problems.push(SettingsProblem::Inconsistent { rule });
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

    /// The form a word is compared in: its normal form in one spelling (digits of every script
    /// as ASCII digits; a number word as its value), or that of the first word of its group of
    /// equivalents.
    #[must_use]
    pub fn compared_form(&self, word: &str) -> String {
        let base = self.base_form(word);
        let first = self
            .same
            .get(&base)
            .or_else(|| self.same.get(&normal_form(word)));
        first.map_or(base, |first| self.base_form(first))
    }

    /// The value of a number word, if it is one.
    #[must_use]
    pub fn number_value(&self, word: &str) -> Option<u64> {
        self.numbers.get(&normal_form(word)).copied()
    }

    /// True when the word may stand inside a spoken number and adds nothing.
    #[must_use]
    pub fn is_number_joiner(&self, word: &str) -> bool {
        self.joiners.contains(&normal_form(word))
    }

    /// True when the word starts the decimal part of a spoken number.
    #[must_use]
    pub fn is_decimal_point(&self, word: &str) -> bool {
        self.points.contains(&normal_form(word))
    }

    /// True when a word is one of the language's unit words, or how it writes one.
    #[must_use]
    pub fn names_unit(&self, word: &str) -> bool {
        let normal = normal_form(word);
        self.units.contains_key(&normal)
            || self
                .units
                .values()
                .any(|written| normal_form(written) == normal)
    }

    /// How the language writes a unit word, by its normal form.
    #[must_use]
    pub fn unit(&self, word: &str) -> Option<&str> {
        self.units.get(&normal_form(word)).map(String::as_str)
    }

    /// The command a whole phrase is, if it is one.
    #[must_use]
    pub fn command(&self, text: &str) -> Option<VoiceCommand> {
        self.commands.get(&normal_phrase(text)).copied()
    }

    /// The command pattern a whole phrase fits, with the heard words it carries.
    #[must_use]
    pub fn pattern(&self, text: &str) -> Option<Matched> {
        match_patterns(&self.patterns, text)
    }

    /// True when a whole answer is one of the phrases recognisers invent over silence.
    #[must_use]
    pub fn is_phantom(&self, text: &str) -> bool {
        !self.phantoms.is_empty() && self.phantoms.contains(&normal_phrase(text))
    }

    /// How far a phrase alone may be from a field's spoken name to be asked about; 0: never.
    #[must_use]
    pub fn near_heading(&self) -> Permille {
        self.near_heading
    }

    /// True when a change of this word changes the meaning: it is listed, holds a digit, or is
    /// compared in the form of a word that is (an equivalent of a decisive word, a number word).
    #[must_use]
    pub fn is_decisive(&self, word: &str) -> bool {
        if self.is_listed_decisive(word) {
            return true;
        }
        let compared = self.compared_form(word);
        (self.digits_are_decisive && has_digit(&compared))
            || self.more.decisive_forms.contains(&compared)
    }

    /// True when the word itself is decisive: listed, or holding a digit.
    fn is_listed_decisive(&self, word: &str) -> bool {
        (self.digits_are_decisive && has_digit(word)) || self.decisive.contains(&normal_form(word))
    }
}

/// True when a word holds a digit of any script.
fn has_digit(word: &str) -> bool {
    word.chars().any(char::is_numeric)
}

/// A phrase in normal form: its words' normal forms joined by one space.
pub(crate) fn normal_phrase(text: &str) -> String {
    let words = text
        .split_whitespace()
        .map(normal_form)
        .filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

/// Each word of every group mapped to its group's first word, all in the form `base` gives.
fn equivalence_map(
    groups: &[Vec<String>],
    base: impl Fn(&str) -> String,
) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for group in groups {
        let Some(first) = group.first().map(|word| base(word)) else {
            continue;
        };
        for word in group {
            let _earlier = map.entry(base(word)).or_insert_with(|| first.clone());
        }
    }
    map
}

/// A word in lower case without the punctuation around it, for comparing two hearings and
/// matching phrases. Marks that combine with a letter (vowel signs, a hasanta or virama, a
/// nukta) count as letters, so a word ending in one keeps it; a full stop or a danda (`।`, `॥`)
/// is punctuation.
#[must_use]
pub fn normal_form(word: &str) -> String {
    word.trim_matches(|letter: char| !letter.is_alphanumeric() && !is_mark(letter))
        .to_lowercase()
}

/// True when a host's name or id is neither empty nor too long.
pub(crate) fn name_is_valid(name: &str) -> bool {
    let length = u64::try_from(name.chars().count()).unwrap_or(u64::MAX);
    length > 0 && length <= NAME_CHARS_MAX.default
}

/// Every problem of a language's own lists, reported at once.
fn check_draft(draft: &LanguageDraft, problems: &mut Vec<SettingsProblem>) {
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
    check_list_length("phantoms", draft.phantoms.len(), problems);
    check_list_length("number words", draft.number_words.len(), problems);
    check_list_length("units", draft.units.len(), problems);
    check_list_length("commands", draft.commands.len(), problems);
    check_list_length("command patterns", draft.patterns.len(), problems);
    check_commands(draft, problems);
    let equivalent_words: usize = draft.equivalents.iter().map(Vec::len).sum();
    check_list_length("equivalent words", equivalent_words, problems);
    check_permille(
        FOREIGN_SHARE_PERMILLE,
        draft.foreign_share_permille,
        problems,
    );
    check_permille(NEAR_HEADING_PERMILLE, draft.near_heading_permille, problems);
}

/// Reports a value outside its bound.
fn check_permille(bound: Bound, value: u16, problems: &mut Vec<SettingsProblem>) {
    let value = u64::from(value);
    if !bound.allows(value) {
        let name = bound.name;
        problems.push(SettingsProblem::OutOfRange { name, value });
    }
}

/// Fixed phrases are commands without heard words; a pattern has a prefix, and a middle exactly
/// when it is a change.
fn check_commands(draft: &LanguageDraft, problems: &mut Vec<SettingsProblem>) {
    if draft
        .commands
        .iter()
        .any(|(_, command)| command.takes_words())
    {
        let rule = "a fixed command phrase takes no heard words";
        problems.push(SettingsProblem::Inconsistent { rule });
    }
    let checked = draft.patterns.iter().map(CheckedPattern::of);
    check_patterns(&checked.collect::<Vec<_>>(), problems);
}

/// Every problem of checked patterns.
fn check_patterns(patterns: &[CheckedPattern], problems: &mut Vec<SettingsProblem>) {
    let bad = |pattern: &CheckedPattern| {
        let is_change = pattern.command == VoiceCommand::Change;
        !pattern.command.takes_words()
            || pattern.prefix.is_empty()
            || pattern.middle.is_empty() == is_change
    };
    if patterns.iter().any(bad) {
        let rule = "a command pattern has a prefix, and a middle exactly when it is a change";
        problems.push(SettingsProblem::Inconsistent { rule });
    }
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
        self.more
            .encode_with((self.digits_are_decisive, self.near_heading), out);
        self.foreign_share.encode(out);
        pairs(out, &self.same);
        out.list(&self.phantoms.iter().cloned().collect::<Vec<_>>());
        pairs(out, &self.numbers);
        out.list(&self.joiners.iter().cloned().collect::<Vec<_>>());
        out.list(&self.points.iter().cloned().collect::<Vec<_>>());
        pairs(out, &self.units);
        pairs(out, &self.commands);
        let written: Vec<CommandPattern> =
            self.patterns.iter().map(CheckedPattern::written).collect();
        out.list(&written);
    }
}

/// Writes a map as a list of its keys and values, in the order of its keys.
fn pairs<V: Encode>(out: &mut Encoder, map: &BTreeMap<String, V>) {
    out.u64(u64::try_from(map.len()).unwrap_or(u64::MAX));
    for (key, value) in map {
        out.text(key);
        value.encode(out);
    }
}

impl Language {
    /// Reads a language as `encode` wrote it, without checking it: see `recheck`.
    pub(crate) fn decoded(input: &mut Decoder<'_>) -> Result<Language, DecodeError> {
        let code = input.text()?;
        let scripts = input.ordered_list()?.into_iter().collect();
        let words = input.list::<String>()?.into();
        let decisive = input.ordered_list()?.into_iter().collect();
        let (digits_are_decisive, more, near_heading) = More::decoded(input)?;
        let mut language = Language {
            code,
            scripts,
            words,
            decisive,
            digits_are_decisive,
            more,
            near_heading,
            foreign_share: Permille::decode(input)?,
            same: input.ordered_pairs()?.into_iter().collect(),
            phantoms: input.ordered_list()?.into_iter().collect(),
            numbers: input.ordered_pairs()?.into_iter().collect(),
            joiners: input.ordered_list()?.into_iter().collect(),
            points: input.ordered_list()?.into_iter().collect(),
            units: input.ordered_pairs()?.into_iter().collect(),
            commands: input.ordered_pairs()?.into_iter().collect(),
            patterns: input
                .list::<CommandPattern>()?
                .iter()
                .map(CheckedPattern::raw)
                .collect(),
        };
        language.derive();
        Ok(language)
    }

    /// Runs the checks of `check` again on a language read back from bytes. Its words are kept
    /// as read: they were put in normal form when the settings were first checked.
    pub(crate) fn recheck(&self, problems: &mut Vec<SettingsProblem>) {
        if !name_is_valid(&self.code) {
            let what = "language code";
            problems.push(SettingsProblem::BadName { what });
        }
        if self.scripts.is_empty() {
            let what = "scripts of a language";
            problems.push(SettingsProblem::Missing { what });
        }
        check_list_length("word list", self.words.len(), problems);
        check_list_length("decisive words", self.decisive.len(), problems);
        check_list_length("phantoms", self.phantoms.len(), problems);
        check_list_length("number words", self.numbers.len(), problems);
        check_list_length("units", self.units.len(), problems);
        check_list_length("commands", self.commands.len(), problems);
        check_list_length("command patterns", self.patterns.len(), problems);
        if self.commands.values().any(|command| command.takes_words()) {
            let rule = "a fixed command phrase takes no heard words";
            problems.push(SettingsProblem::Inconsistent { rule });
        }
        check_patterns(&self.patterns, problems);
        self.check_patterns_read(problems);
        self.more.check(problems);
        check_list_length("equivalent words", self.same.len(), problems);
        check_permille(FOREIGN_SHARE_PERMILLE, self.foreign_share.get(), problems);
        check_permille(NEAR_HEADING_PERMILLE, self.near_heading.get(), problems);
        let groups: Vec<Vec<String>> = self
            .same
            .iter()
            .filter(|(word, first)| word != first)
            .map(|(word, first)| vec![first.clone(), word.clone()])
            .collect();
        self.check_equivalents(&groups, problems);
    }
}

impl Language {
    /// A pattern read back must be in the form the check gives it: written again and checked,
    /// it is the same.
    fn check_patterns_read(&self, problems: &mut Vec<SettingsProblem>) {
        let canonical =
            |pattern: &CheckedPattern| CheckedPattern::of(&pattern.written()) == *pattern;
        if !self.patterns.iter().all(canonical) {
            let rule = "command patterns are in normal form";
            problems.push(SettingsProblem::Inconsistent { rule });
        }
    }
}

impl std::fmt::Debug for Language {
    /// The code and the sizes of the lists only: a vocabulary may itself be private.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Language")
            .field("code", &self.code)
            .field("words", &self.words.len())
            .field("decisive", &self.decisive.len())
            .field("phantoms", &self.phantoms.len())
            .field("number_words", &self.numbers.len())
            .field("units", &self.units.len())
            .finish()
    }
}
