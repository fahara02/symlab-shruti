//! The rules for changes of form, as engine code: given the same words and the same settings
//! they always write the same thing, so the core can compute and check every form itself.

use crate::model::defaults::{FULL_STOP_WRITTEN, NEW_LINE_WRITTEN, NEW_PARAGRAPH_WRITTEN};
use crate::model::form::Rule;
use crate::model::language::Language;

/// A number below this is made of a ten and a unit at most ("twenty five").
const HUNDRED: u64 = 100;
/// Tens below this are teens and stand alone.
const TWENTY: u64 = 20;
/// Units are below this.
const TEN: u64 = 10;
/// Scales from this on close a group ("thousand").
const THOUSAND: u64 = 1_000;

/// What a rule writes for words, or `None` when it does not apply to them.
#[must_use]
pub fn apply(rule: Rule, words: &[&str], language: &Language) -> Option<String> {
    match rule {
        Rule::Number => decimal(words, language).map(|digits| language.with_digits(&digits)),
        Rule::Unit => match words {
            [word] => language.unit(word).map(str::to_owned),
            _ => None,
        },
        Rule::NewLine | Rule::NewParagraph | Rule::FullStop => text_mark(rule, words, language),
    }
}

/// What a text command writes, when the words are, as a whole, that command's phrase.
fn text_mark(rule: Rule, words: &[&str], language: &Language) -> Option<String> {
    let said = language.command(&words.join(" "))?;
    if Some(said) != rule.command() {
        return None;
    }
    let written = match rule {
        Rule::NewLine => NEW_LINE_WRITTEN,
        Rule::NewParagraph => NEW_PARAGRAPH_WRITTEN,
        Rule::FullStop | Rule::Number | Rule::Unit => FULL_STOP_WRITTEN,
    };
    Some(written.to_owned())
}

/// A spoken number with an optional decimal part: the whole number before a decimal-point
/// word, then each digit word after it.
fn decimal(words: &[&str], language: &Language) -> Option<String> {
    let point = words
        .iter()
        .position(|word| language.is_decimal_point(word));
    let Some(point) = point else {
        return number(words, language).map(|value| value.to_string());
    };
    let whole = number(words.get(..point)?, language)?;
    let fraction = words.get(point.checked_add(1)?..)?;
    if fraction.is_empty() {
        return None;
    }
    let digits: Option<String> = fraction
        .iter()
        .map(|word| {
            language
                .number_value(word)
                .filter(|value| *value < TEN)
                .map(|value| value.to_string())
        })
        .collect();
    Some(format!("{whole}.{}", digits?))
}

/// The value of spoken number words, by the language's number words. Words must form a number
/// the way it is spoken: "twenty five", "one hundred and five", "two thousand"; "five five" is
/// not a number.
fn number(words: &[&str], language: &Language) -> Option<u64> {
    let joins = |word: Option<&&str>| word.is_some_and(|w| language.is_number_joiner(w));
    if words.is_empty() || joins(words.first()) || joins(words.last()) {
        return None;
    }
    let mut sum = NumberSum::default();
    for word in words.iter().filter(|w| !language.is_number_joiner(w)) {
        sum.take(language.number_value(word)?)?;
    }
    sum.total.checked_add(sum.group)?.checked_add(sum.small)
}

/// A spoken number being summed: closed groups of thousands, the hundreds of the open group, and
/// what stands below a hundred.
#[derive(Default)]
struct NumberSum {
    total: u64,
    group: u64,
    small: u64,
}

impl NumberSum {
    /// Takes the next word's value; `None` when the words are no number.
    fn take(&mut self, value: u64) -> Option<()> {
        if value >= THOUSAND {
            let whole = self.group.checked_add(self.small)?.max(1);
            self.total = self.total.checked_add(whole.checked_mul(value)?)?;
            (self.group, self.small) = (0, 0);
        } else if value == HUNDRED {
            self.group = self
                .group
                .checked_add(self.small.max(1).checked_mul(HUNDRED)?)?;
            self.small = 0;
        } else {
            self.small = add_small(self.small, value)?;
        }
        Some(())
    }
}

/// Adds a number below a hundred to what stands below a hundred: a unit may follow a ten, and
/// anything may follow nothing; all else is not a number.
fn add_small(small: u64, value: u64) -> Option<u64> {
    let ten_waiting = small >= TWENTY && small.checked_rem(TEN) == Some(0);
    let fits = small == 0 || (ten_waiting && value < TEN && value > 0);
    if !fits || value >= HUNDRED {
        return None;
    }
    small.checked_add(value)
}

#[cfg(test)]
mod tests {
    use super::apply;
    use crate::model::form::Rule;
    use crate::model::language::{Language, LanguageDraft};
    use crate::model::script::Script;

    fn english() -> Language {
        let mut draft = LanguageDraft::new("en", &[Script::Latin]);
        let numbers = [
            ("zero", 0),
            ("one", 1),
            ("two", 2),
            ("five", 5),
            ("eighteen", 18),
            ("twenty", 20),
            ("hundred", 100),
            ("thousand", 1_000),
        ];
        draft.number_words = numbers.iter().map(|(w, v)| ((*w).to_owned(), *v)).collect();
        draft.number_joiners = vec!["and".to_owned()];
        draft.decimal_points = vec!["point".to_owned()];
        draft.units = vec![("millimetres".to_owned(), "mm".to_owned())];
        Language::check(&draft, &mut Vec::new())
    }

    // covers: REQ-WORD-003
    #[test]
    fn spoken_numbers_are_written_as_digits() {
        let language = english();
        let number = |words: &[&str]| apply(Rule::Number, words, &language);
        assert_eq!(number(&["eighteen"]), Some("18".to_owned()));
        assert_eq!(number(&["twenty", "five"]), Some("25".to_owned()));
        assert_eq!(
            number(&["one", "hundred", "and", "five"]),
            Some("105".to_owned())
        );
        assert_eq!(
            number(&["two", "thousand", "twenty"]),
            Some("2020".to_owned())
        );
        assert_eq!(number(&["zero"]), Some("0".to_owned()));
        assert_eq!(
            number(&["eighteen", "point", "five"]),
            Some("18.5".to_owned())
        );
        assert_eq!(
            number(&["zero", "point", "zero", "five"]),
            Some("0.05".to_owned())
        );
    }

    // covers: REQ-WORD-003
    #[test]
    fn words_that_are_not_a_number_are_refused() {
        let language = english();
        let cases: [&[&str]; 8] = [
            &["five", "five"],
            &["eighteen", "five"],
            &["and", "five"],
            &["left"],
            &[],
            &["point", "five"],
            &["five", "point"],
            &["five", "point", "twenty"],
        ];
        for words in cases {
            assert_eq!(apply(Rule::Number, words, &language), None, "{words:?}");
        }
    }

    // covers: REQ-WORD-003
    #[test]
    fn units_are_written_by_the_language() {
        let language = english();
        assert_eq!(
            apply(Rule::Unit, &["millimetres"], &language),
            Some("mm".to_owned())
        );
        assert_eq!(apply(Rule::Unit, &["metres"], &language), None);
    }

    // covers: REQ-DOUBT-013
    #[test]
    fn the_number_rule_writes_digits_in_the_script_of_digit_zero() {
        let mut draft = LanguageDraft::new("bn", &[Script::Bengali]);
        draft.number_words = vec![("বারো".to_owned(), 12)];
        draft.digit_zero = Some('\u{09E6}');
        let language = Language::check(&draft, &mut Vec::new());
        assert_eq!(
            apply(Rule::Number, &["বারো"], &language).as_deref(),
            Some("১২")
        );
        draft.digit_zero = None;
        let language = Language::check(&draft, &mut Vec::new());
        assert_eq!(
            apply(Rule::Number, &["বারো"], &language).as_deref(),
            Some("12")
        );
    }
}
