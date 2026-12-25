//! A language's grammar for telling where a sentence may end and where one may begin: its
//! closed word classes, named by the Universal Dependencies part-of-speech tags (DET, ADP, AUX,
//! PART with a negation feature, CCONJ, SCONJ, PRON, NUM, and INTJ for yes and no), the words
//! that need a head after them, bound case endings, and the side its heads stand on.
//!
//! This file holds no word of any language: the words are data, in `grammar/data.rs` for the
//! languages shipped, or given by the host in `LanguageDraft::grammar`. The rule that reads them
//! is in `joining.rs`.

use std::collections::BTreeMap;

use crate::encoding::reader::{DecodeError, Decoder};
use crate::encoding::writer::Encoder;
use crate::model::defaults::WORD_LIST_MAX;
use crate::model::language::normal_form;
use crate::model::problem::SettingsProblem;
use crate::model::spelling::folded;

/// A word's key in a grammar: its normal form in one spelling.
#[must_use]
pub fn key(word: &str) -> String {
    normal_form(&folded(word))
}

pub mod data;

/// A closed word class, by its Universal Dependencies tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WordClass {
    /// DET: articles and determiners. A phrase opened by one needs its noun.
    Determiner,
    /// ADP: prepositions or postpositions. They need the words they govern.
    Adposition,
    /// AUX: auxiliaries and copulas.
    Auxiliary,
    /// PART with `Polarity=Neg`: the negator. Before its word in a head-initial language, at
    /// the end of the clause in a head-final one.
    Negator,
    /// CCONJ: coordinating conjunctions.
    Coordinator,
    /// SCONJ: subordinating conjunctions.
    Subordinator,
    /// PRON: pronouns, also the empty subject ("there" in "there is").
    Pronoun,
    /// NUM: number words. Digits are numbers without being listed.
    Number,
    /// INTJ that answers a question: yes and no.
    Answer,
    /// Words that need a head after them, such as a side or a position said before its noun,
    /// where a language has that class. Not a UD tag: a part of ADJ the language names.
    NeedsHead,
}

impl WordClass {
    /// Every class, in order.
    pub const ALL: [WordClass; 10] = [
        WordClass::Determiner,
        WordClass::Adposition,
        WordClass::Auxiliary,
        WordClass::Negator,
        WordClass::Coordinator,
        WordClass::Subordinator,
        WordClass::Pronoun,
        WordClass::Number,
        WordClass::Answer,
        WordClass::NeedsHead,
    ];

    /// The class's bit in a set of classes.
    #[must_use]
    pub const fn bit(self) -> u16 {
        match self {
            WordClass::Determiner => 1,
            WordClass::Adposition => 1 << 1,
            WordClass::Auxiliary => 1 << 2,
            WordClass::Negator => 1 << 3,
            WordClass::Coordinator => 1 << 4,
            WordClass::Subordinator => 1 << 5,
            WordClass::Pronoun => 1 << 6,
            WordClass::Number => 1 << 7,
            WordClass::Answer => 1 << 8,
            WordClass::NeedsHead => 1 << 9,
        }
    }
}

/// Every class bit together.
const ALL_BITS: u16 = (1 << 10) - 1;

/// The side a language's heads stand on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HeadDirection {
    /// Heads first (English, Spanish): prepositions, the verb before its object, the negator
    /// before what it denies.
    #[default]
    Initial,
    /// Heads last (Bangla, Hindi): postpositions, the verb and its negator at the end.
    Final,
}

/// A grammar as the host writes it. Empty (the default): the grammar shipped for the
/// language's code is used, if there is one (`grammar::data`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GrammarDraft {
    /// The side heads stand on.
    pub head: HeadDirection,
    /// Words by class. A word may be in more than one class ("no" is a determiner and an
    /// answer).
    pub words: Vec<(WordClass, Vec<String>)>,
    /// Bound case endings that mark a word as governed, for languages that write their
    /// adpositions on the word (a locative ending): a word not in any class that ends in one,
    /// and is longer than it, counts as an adposition.
    pub case_endings: Vec<String>,
    /// Genitive endings written on the word, for head-final languages: a word in no listed
    /// class that ends in one modifies a head that follows it.
    pub genitive_endings: Vec<String>,
    /// Endings that mark a case on a noun or a person on a verb alike (Bangla -এ), so they
    /// prove neither: a word in no listed class that ends in one may be case-marked.
    pub ambiguous_endings: Vec<String>,
    /// What ends a sentence in writing, such as `"."`; used between typed and spoken words.
    pub stop: String,
}

impl GrammarDraft {
    /// The grammar shipped for a language's code (`en`, `bn`, `es`), to start from.
    #[must_use]
    pub fn shipped(code: &str) -> Option<GrammarDraft> {
        data::draft(code)
    }

    /// True when nothing is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.head == HeadDirection::Initial
            && self.words.iter().all(|(_, words)| words.is_empty())
            && self.case_endings.is_empty()
            && self.genitive_endings.is_empty()
            && self.ambiguous_endings.is_empty()
            && self.stop.is_empty()
    }
}

/// The most words a grammar may hold, over all its classes and endings.
pub const GRAMMAR_WORDS_MAX: u64 = WORD_LIST_MAX.max;

/// A checked grammar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grammar {
    head: HeadDirection,
    classes: BTreeMap<String, u16>,
    endings: Vec<String>,
    genitives: Vec<String>,
    ambiguous: Vec<String>,
    stop: String,
}

impl Grammar {
    /// The grammar of a draft; problems go into `problems`.
    pub(crate) fn of(draft: &GrammarDraft, problems: &mut Vec<SettingsProblem>) -> Grammar {
        let grammar = Grammar::unchecked(draft);
        let count = grammar
            .classes
            .len()
            .saturating_add(grammar.endings.len())
            .saturating_add(grammar.genitives.len())
            .saturating_add(grammar.ambiguous.len());
        if u64::try_from(count).unwrap_or(u64::MAX) > GRAMMAR_WORDS_MAX {
            let (what, max) = ("grammar words", GRAMMAR_WORDS_MAX);
            problems.push(SettingsProblem::TooMany { what, max });
        }
        if draft
            .case_endings
            .iter()
            .chain(&draft.genitive_endings)
            .chain(&draft.ambiguous_endings)
            .any(|ending| key(ending).is_empty())
            || draft
                .words
                .iter()
                .any(|(_, words)| words.iter().any(|word| key(word).is_empty()))
        {
            let rule = "a grammar word or case ending is not empty";
            problems.push(SettingsProblem::Inconsistent { rule });
        }
        if grammar.stop.chars().count() > 4 {
            let rule = "a grammar's stop is at most 4 letters";
            problems.push(SettingsProblem::Inconsistent { rule });
        }
        grammar
    }

    /// The grammar of a draft, unchecked: for the data shipped, which tests check.
    #[must_use]
    pub fn unchecked(draft: &GrammarDraft) -> Grammar {
        let mut classes: BTreeMap<String, u16> = BTreeMap::new();
        for (class, words) in &draft.words {
            for word in words {
                let entry = classes.entry(key(word)).or_default();
                *entry |= class.bit();
            }
        }
        let _empty = classes.remove("");
        let mut endings: Vec<String> = draft
            .case_endings
            .iter()
            .map(|ending| key(ending))
            .collect();
        endings.sort();
        endings.dedup();
        let genitives = keys(&draft.genitive_endings);
        let ambiguous = keys(&draft.ambiguous_endings);
        Grammar {
            head: draft.head,
            classes,
            endings,
            genitives,
            ambiguous,
            stop: draft.stop.clone(),
        }
    }

    /// True when nothing is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.head == HeadDirection::Initial
            && self.classes.is_empty()
            && self.endings.is_empty()
            && self.genitives.is_empty()
            && self.ambiguous.is_empty()
            && self.stop.is_empty()
    }

    /// The side heads stand on.
    #[must_use]
    pub fn head(&self) -> HeadDirection {
        self.head
    }

    /// What ends a sentence in writing; empty when not set.
    #[must_use]
    pub fn stop(&self) -> &str {
        &self.stop
    }

    /// The classes of a word, as bits (`WordClass::bit`), by its normal form; a word in no
    /// listed class that ends in a case ending counts as an adposition.
    #[must_use]
    pub fn classes(&self, word: &str) -> u16 {
        let normal = key(word);
        if let Some(bits) = self.classes.get(&normal) {
            return *bits;
        }
        if ends_in(&normal, &self.endings) {
            WordClass::Adposition.bit()
        } else {
            0
        }
    }

    /// True when the word is in no listed class and ends in a case ending: a governed noun.
    #[must_use]
    pub fn case_marked(&self, word: &str) -> bool {
        let normal = key(word);
        !self.classes.contains_key(&normal) && ends_in(&normal, &self.endings)
    }

    /// True when the word is in no listed class and ends in an ending that may mark a case or a
    /// verb alike.
    #[must_use]
    pub fn maybe_case_marked(&self, word: &str) -> bool {
        let normal = key(word);
        !self.classes.contains_key(&normal) && ends_in(&normal, &self.ambiguous)
    }

    /// True when the word is in no listed class and ends in a genitive ending.
    #[must_use]
    pub fn genitive(&self, word: &str) -> bool {
        let normal = key(word);
        !self.classes.contains_key(&normal) && ends_in(&normal, &self.genitives)
    }

    /// True when the word is in the class.
    #[must_use]
    pub fn is(&self, word: &str, class: WordClass) -> bool {
        self.classes(word) & class.bit() != 0
    }

    /// Writes the grammar.
    pub(crate) fn encode(&self, out: &mut Encoder) {
        out.bool(self.head == HeadDirection::Final);
        out.u64(u64::try_from(self.classes.len()).unwrap_or(u64::MAX));
        for (word, bits) in &self.classes {
            out.text(word);
            out.u64(u64::from(*bits));
        }
        out.list(&self.endings);
        out.list(&self.genitives);
        out.list(&self.ambiguous);
        out.text(&self.stop);
    }

    /// Reads what `encode` wrote.
    pub(crate) fn decoded(input: &mut Decoder<'_>) -> Result<Grammar, DecodeError> {
        let head = if input.bool()? {
            HeadDirection::Final
        } else {
            HeadDirection::Initial
        };
        let at = input.position();
        let pairs = input.ordered_pairs::<String, u64>()?;
        let mut classes = BTreeMap::new();
        for (word, bits) in pairs {
            let bits = u16::try_from(bits)
                .ok()
                .filter(|bits| *bits != 0 && bits & !ALL_BITS == 0)
                .ok_or(DecodeError::BadNumber { at })?;
            let _none = classes.insert(word, bits);
        }
        let endings = input.ordered_list::<String>()?;
        let genitives = input.ordered_list::<String>()?;
        let ambiguous = input.ordered_list::<String>()?;
        let stop = input.text()?;
        Ok(Grammar {
            head,
            classes,
            endings,
            genitives,
            ambiguous,
            stop,
        })
    }
}

/// Endings as keys, sorted, each once.
fn keys(endings: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = endings.iter().map(|ending| key(ending)).collect();
    keys.sort();
    keys.dedup();
    keys
}

/// True when a word is longer than one of the endings and ends in it.
fn ends_in(word: &str, endings: &[String]) -> bool {
    endings
        .iter()
        .any(|ending| word.len() > ending.len() && word.ends_with(ending.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-JOIN-006
    #[test]
    fn a_grammar_reads_back_as_written() {
        for code in data::CODES {
            let grammar = data::shipped(code).unwrap();
            let mut out = Encoder::new();
            let start = out.bytes().len();
            grammar.encode(&mut out);
            let bytes = out.bytes().get(start..).unwrap().to_vec();
            let read = Grammar::decoded(&mut Decoder::new(&bytes)).unwrap();
            assert_eq!(read, grammar, "{code}");
            let mut problems = Vec::new();
            let _checked = Grammar::of(&data::draft(code).unwrap(), &mut problems);
            assert!(problems.is_empty(), "{code}: {problems:?}");
        }
    }
}
