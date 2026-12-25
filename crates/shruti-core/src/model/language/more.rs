//! The settings a language gained after 0.1.0 (commands at the end of a phrase, the script
//! digits are written in) and the forms derived from its lists for comparing two hearings.
//!
//! In the byte form they stand behind the truth value `digits_are_decisive`: its byte is 0 or 1
//! as before when every new setting has its default, so a language of 0.1.0 encodes and reads
//! exactly as it did; it is 2 or 3 (bit 1 set) when one does not, and the new settings follow.

use std::collections::{BTreeMap, BTreeSet};

use crate::base::units::Permille;
use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};
use crate::model::defaults::WORD_LIST_MAX;
use crate::model::form::VoiceCommand;
use crate::model::grammar::{Grammar, data};
use crate::model::language::{Language, LanguageDraft, normal_form, normal_phrase};
use crate::model::problem::SettingsProblem;
use crate::model::spelling::{folded, is_digit_zero, written_with};

/// The bit of the `digits_are_decisive` byte that says the new settings follow.
const EXTENDED: u8 = 2;
/// The bit that says a grammar the host gave follows (after the new settings, when they do).
const GRAMMAR: u8 = 4;
/// The bit that says a near-heading limit other than 0 follows (after the grammar, when it
/// does): a language read from 0.1.0 has none, so it never asks about a misheard heading.
const NEAR_HEADING: u8 = 8;

/// The bit of the `digits_are_decisive` byte that says the settings of spoken changes follow:
/// the decisive words hidden in longer words, and the phrases of agreement.
const CHANGES: u8 = 16;

/// The phrases of agreement of English, when its settings name none.
const ENGLISH_AGREEMENTS: [&str; 3] = ["that's right", "that is right", "correct"];

/// A language's newer settings, and the forms derived from its lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct More {
    /// Fixed commands that also act at the end of a phrase.
    trailing: BTreeSet<VoiceCommand>,
    /// The zero of the digits phrases are written in.
    digit_zero: Option<char>,
    /// "scratch that" takes back only the last sentence of a phrase.
    undo_last_sentence: bool,
    /// Longer words that hold a decisive word, in normal form.
    hidden_decisive: BTreeSet<String>,
    /// Phrases of agreement in normal form; `None`: the language's defaults.
    agreements: Option<BTreeSet<String>>,
    /// The grammar the host gave; empty: the one shipped for the code.
    given_grammar: Grammar,
    /// Derived: the grammar in use, the host's or the one shipped.
    grammar: Grammar,
    /// Derived: the compared forms of the decisive words.
    pub(super) decisive_forms: BTreeSet<String>,
    /// Derived: the number words in their folded spelling, with their values.
    numbers_folded: BTreeMap<String, u64>,
}

impl More {
    /// The newer settings of a draft; the derived forms follow with `Language::derive`.
    pub(super) fn of(draft: &LanguageDraft, problems: &mut Vec<SettingsProblem>) -> More {
        let grammar = if draft.grammar.is_empty() {
            Grammar::default()
        } else {
            Grammar::of(&draft.grammar, problems)
        };
        More {
            trailing: draft.trailing_commands.iter().copied().collect(),
            digit_zero: draft.digit_zero,
            undo_last_sentence: draft.undo_last_sentence,
            hidden_decisive: draft
                .hidden_decisive
                .iter()
                .map(|word| normal_form(word))
                .collect(),
            agreements: draft.agreements.as_ref().map(|phrases| {
                phrases
                    .iter()
                    .map(|phrase| agreement_form(phrase))
                    .collect()
            }),
            given_grammar: grammar,
            ..More::default()
        }
    }

    /// True when every newer setting has its default.
    fn is_default(&self) -> bool {
        self.trailing.is_empty() && self.digit_zero.is_none() && !self.undo_last_sentence
    }

    /// Writes the settings of spoken changes, the hidden decisive words and the agreements,
    /// when one is not its default.
    fn encode_changes(&self, out: &mut Encoder) {
        if self.changes_default() {
            return;
        }
        out.list(&self.hidden_decisive.iter().cloned().collect::<Vec<_>>());
        out.bool(self.agreements.is_some());
        if let Some(agreements) = &self.agreements {
            out.list(&agreements.iter().cloned().collect::<Vec<_>>());
        }
    }

    /// True when the settings of spoken changes have their defaults.
    fn changes_default(&self) -> bool {
        self.hidden_decisive.is_empty() && self.agreements.is_none()
    }

    /// Every problem of the newer settings.
    pub(super) fn check(&self, problems: &mut Vec<SettingsProblem>) {
        let can_trail = |command: &VoiceCommand| !command.takes_words() && !command.moves_cursor();
        if !self.trailing.iter().all(can_trail) {
            let rule =
                "a command at the end of a phrase is a fixed phrase that does not move the cursor";
            problems.push(SettingsProblem::Inconsistent { rule });
        }
        let length = u64::try_from(self.trailing.len()).unwrap_or(u64::MAX);
        if length > WORD_LIST_MAX.default {
            let (what, max) = ("trailing commands", WORD_LIST_MAX.default);
            problems.push(SettingsProblem::TooMany { what, max });
        }
        let hidden = u64::try_from(self.hidden_decisive.len()).unwrap_or(u64::MAX);
        let agreements = self.agreements.as_ref().map_or(0, BTreeSet::len);
        let agreements = u64::try_from(agreements).unwrap_or(u64::MAX);
        for (what, length) in [
            ("hidden decisive words", hidden),
            ("agreements", agreements),
        ] {
            if length > WORD_LIST_MAX.default {
                let max = WORD_LIST_MAX.default;
                problems.push(SettingsProblem::TooMany { what, max });
            }
        }
        if self.digit_zero.is_some_and(|zero| !is_digit_zero(zero)) {
            let rule = "digit_zero is the zero of a run of decimal digits";
            problems.push(SettingsProblem::Inconsistent { rule });
        }
    }

    /// Writes `digits_are_decisive`, the newer settings when one is not its default, the
    /// grammar the host gave, and the near-heading limit when it is not 0.
    pub(super) fn encode_with(
        &self,
        (digits_are_decisive, near_heading): (bool, Permille),
        out: &mut Encoder,
    ) {
        let extended = !self.is_default();
        let grammar = !self.given_grammar.is_empty();
        let near = near_heading.get() != 0;
        let changes = if self.changes_default() { 0 } else { CHANGES };
        let flag = if extended { EXTENDED } else { 0 }
            | if grammar { GRAMMAR } else { 0 }
            | if near { NEAR_HEADING } else { 0 }
            | changes;
        out.tag(u8::from(digits_are_decisive) | flag);
        if extended {
            out.list(&self.trailing.iter().copied().collect::<Vec<_>>());
            let zero = self.digit_zero.map(u64::from);
            out.option(zero.as_ref());
            out.bool(self.undo_last_sentence);
        }
        if grammar {
            self.given_grammar.encode(out);
        }
        if near {
            near_heading.encode(out);
        }
        self.encode_changes(out);
    }

    /// Reads what `encode_with` wrote: `digits_are_decisive`, the newer settings, the grammar
    /// and the near-heading limit (0 when none was written).
    pub(super) fn decoded(input: &mut Decoder<'_>) -> Result<(bool, More, Permille), DecodeError> {
        let at = input.position();
        let byte = input.tag()?;
        if byte > (CHANGES | NEAR_HEADING | GRAMMAR | EXTENDED | 1) {
            return Err(DecodeError::BadTag { at });
        }
        let digits_are_decisive = (byte & 1) == 1;
        let mut more = if byte & EXTENDED == 0 {
            More::default()
        } else {
            More::decoded_newer(input, at)?
        };
        if byte & GRAMMAR != 0 {
            let grammar_at = input.position();
            more.given_grammar = Grammar::decoded(input)?;
            if more.given_grammar.is_empty() {
                return Err(DecodeError::NotCanonical { at: grammar_at });
            }
        }
        let near_heading = Self::near_heading(input, byte)?;
        if byte & CHANGES != 0 {
            more.hidden_decisive = input.ordered_list()?.into_iter().collect();
            let agreements = if input.bool()? {
                Some(input.ordered_list()?.into_iter().collect())
            } else {
                None
            };
            more.agreements = agreements;
            if more.changes_default() {
                return Err(DecodeError::NotCanonical { at });
            }
        }
        Ok((digits_are_decisive, more, near_heading))
    }

    /// The near-heading limit after the byte, when its bit says one follows; 0 otherwise.
    fn near_heading(input: &mut Decoder<'_>, byte: u8) -> Result<Permille, DecodeError> {
        if byte & NEAR_HEADING == 0 {
            return Ok(Permille::default());
        }
        let near_at = input.position();
        let near = Permille::decode(input)?;
        if near.get() == 0 {
            return Err(DecodeError::NotCanonical { at: near_at });
        }
        Ok(near)
    }

    /// Reads the newer settings that follow the flag `EXTENDED`.
    fn decoded_newer(input: &mut Decoder<'_>, at: u64) -> Result<More, DecodeError> {
        let trailing = input.ordered_list::<VoiceCommand>()?.into_iter().collect();
        let zero_at = input.position();
        let zero = input.option::<u64>()?;
        let digit_zero = match zero {
            Some(code) => {
                let code = u32::try_from(code).ok().and_then(char::from_u32);
                Some(code.ok_or(DecodeError::BadNumber { at: zero_at })?)
            }
            None => None,
        };
        let undo_last_sentence = input.bool()?;
        let more = More {
            trailing,
            digit_zero,
            undo_last_sentence,
            ..More::default()
        };
        if more.is_default() {
            return Err(DecodeError::NotCanonical { at });
        }
        Ok(more)
    }
}

impl Language {
    /// Works out the derived forms, once the lists are in place.
    pub(super) fn derive(&mut self) {
        self.more.grammar = if self.more.given_grammar.is_empty() {
            data::shipped(&self.code).unwrap_or_default()
        } else {
            self.more.given_grammar.clone()
        };
        self.more.numbers_folded = self
            .numbers
            .iter()
            .map(|(word, value)| (normal_form(&folded(word)), *value))
            .collect();
        let forms: BTreeSet<String> = self
            .decisive
            .iter()
            .map(|word| self.compared_form(word))
            .collect();
        self.more.decisive_forms = forms;
    }

    /// A word's normal form in one spelling: digits of every script as ASCII digits, letters
    /// that Unicode writes two ways in one way, and a number word as its value ("twelve" and
    /// "১২" are both "12").
    pub(super) fn base_form(&self, word: &str) -> String {
        let normal = normal_form(word);
        let spelled = normal_form(&folded(word));
        let value = self.numbers.get(&normal);
        let value = value.or_else(|| self.more.numbers_folded.get(&spelled));
        value.map_or(spelled, u64::to_string)
    }

    /// The fixed command that ends a phrase of more words, switched on to act there, with the
    /// position of its first word; the longest such command when several fit.
    #[must_use]
    pub fn trailing_command(&self, words: &[&str]) -> Option<(VoiceCommand, usize)> {
        if self.more.trailing.is_empty() {
            return None;
        }
        (1..words.len()).find_map(|start| {
            let tail = words.get(start..)?.join(" ");
            let command = self.commands.get(&normal_phrase(&tail))?;
            self.more
                .trailing
                .contains(command)
                .then_some((*command, start))
        })
    }

    /// The grammar that tells where a sentence may end and begin: the host's, or the one
    /// shipped for the language's code; empty for a code with none.
    #[must_use]
    pub fn grammar(&self) -> &Grammar {
        &self.more.grammar
    }

    /// True when "scratch that" takes back only the last sentence of a phrase.
    #[must_use]
    pub fn undoes_last_sentence(&self) -> bool {
        self.more.undo_last_sentence
    }

    /// True when the word is listed as a longer word that holds a decisive word.
    #[must_use]
    pub fn hides_decisive(&self, word: &str) -> bool {
        self.more.hidden_decisive.contains(&normal_form(word))
    }

    /// True when the words are a phrase of agreement ("that's right"): the settings' own, or
    /// the language's defaults.
    #[must_use]
    pub fn is_agreement(&self, words: &str) -> bool {
        let form = agreement_form(words);
        match &self.more.agreements {
            Some(agreements) => agreements.contains(&form),
            None if self.code == "en" => ENGLISH_AGREEMENTS.contains(&form.as_str()),
            None => false,
        }
    }

    /// Text with its digits written in the script of `digit_zero`, when it is set.
    #[must_use]
    pub fn with_digits(&self, text: &str) -> String {
        match self.more.digit_zero {
            Some(zero) => written_with(text, zero),
            None => text.to_owned(),
        }
    }
}

/// A phrase of agreement in the form it is compared in: in normal form, with a typographic
/// apostrophe written as a plain one.
fn agreement_form(phrase: &str) -> String {
    normal_phrase(&phrase.replace('\u{2019}', "'"))
}

#[cfg(test)]
mod tests {
    use super::More;
    use crate::base::units::Permille;
    use crate::encoding::reader::{DecodeError, Decoder};
    use crate::encoding::writer::Encoder;
    use crate::model::form::VoiceCommand;

    fn bytes(more: &More, digits: bool) -> Vec<u8> {
        let mut out = Encoder::new();
        let start = out.bytes().len();
        more.encode_with((digits, Permille::default()), &mut out);
        out.bytes()[start..].to_vec()
    }

    // covers: REQ-SAME-002
    #[test]
    fn defaults_encode_as_in_0_1_0_and_set_values_read_back() {
        assert_eq!(bytes(&More::default(), true), vec![1]);
        assert_eq!(bytes(&More::default(), false), vec![0]);
        let set = More {
            trailing: [VoiceCommand::UndoLast].into_iter().collect(),
            digit_zero: Some('\u{09E6}'),
            undo_last_sentence: true,
            ..More::default()
        };
        let written = bytes(&set, true);
        assert_eq!(written[0], 3);
        let read = More::decoded(&mut Decoder::new(&written)).unwrap();
        assert_eq!(read, (true, set, Permille::default()));
    }

    // covers: REQ-FIX-005, REQ-SAME-002
    #[test]
    fn settings_of_spoken_changes_read_back_behind_their_own_bit() {
        let set = More {
            hidden_decisive: ["rightward".to_owned()].into_iter().collect(),
            agreements: Some(["that's right".to_owned()].into_iter().collect()),
            ..More::default()
        };
        let written = bytes(&set, true);
        assert_eq!(written[0], 17);
        let read = More::decoded(&mut Decoder::new(&written)).unwrap();
        assert_eq!(read, (true, set, Permille::default()));
        let both = More {
            undo_last_sentence: true,
            agreements: Some(std::collections::BTreeSet::new()),
            ..More::default()
        };
        let written = bytes(&both, false);
        assert_eq!(written[0], 18);
        let read = More::decoded(&mut Decoder::new(&written)).unwrap();
        assert_eq!(read, (false, both, Permille::default()));
    }

    // covers: REQ-SAME-002
    #[test]
    fn a_flag_without_new_values_or_an_unknown_byte_is_refused() {
        let empty = [2, 0, 0, 0];
        let read = More::decoded(&mut Decoder::new(&empty));
        assert_eq!(read, Err(DecodeError::NotCanonical { at: 0 }));
        let read = More::decoded(&mut Decoder::new(&[32]));
        assert_eq!(read, Err(DecodeError::BadTag { at: 0 }));
        let no_change_settings = [16, 0, 0];
        let read = More::decoded(&mut Decoder::new(&no_change_settings));
        assert_eq!(read, Err(DecodeError::NotCanonical { at: 0 }));
        let bad_zero = [2, 0, 1, 0x80, 0x80, 0xC4, 0x00, 0];
        assert!(More::decoded(&mut Decoder::new(&bad_zero)).is_err());
    }

    // covers: REQ-HEAD-004
    #[test]
    fn a_near_heading_limit_is_written_only_when_not_zero() {
        let mut out = Encoder::new();
        let start = out.bytes().len();
        let limit = Permille::new(300).unwrap();
        More::default().encode_with((true, limit), &mut out);
        let written = out.bytes()[start..].to_vec();
        assert_eq!(written, vec![9, 0xAC, 0x02]);
        let read = More::decoded(&mut Decoder::new(&written)).unwrap();
        assert_eq!(read, (true, More::default(), limit));
        let zero = More::decoded(&mut Decoder::new(&[8, 0]));
        assert_eq!(zero, Err(DecodeError::NotCanonical { at: 1 }));
    }
}
