//! Numbers, patterns of counts and units: words that are never matched loosely.

use crate::text::is_separator;
use crate::{MAX_UNIT_CHARS, MAX_UNITS, NighantuError};

/// The units known without being given, lowercase: metric amounts, lengths, power and rates
/// in Latin letters, and their common Bengali abbreviations (with and without the full stop),
/// with the counting words `টি`, `টা`, `পিস` and `ঘণ্টা` (hours). A unit is read only right
/// after a number.
pub const DEFAULT_UNITS: [&str; 52] = [
    "mg",
    "g",
    "kg",
    "mcg",
    "µg",
    "ml",
    "l",
    "cl",
    "dl",
    "mm",
    "cm",
    "m",
    "km",
    "ft",
    "kw",
    "w",
    "v",
    "mah",
    "hz",
    "khz",
    "mhz",
    "rpm",
    "psi",
    "bar",
    "kpa",
    "°c",
    "%",
    "pc",
    "pcs",
    "x",
    "মি.গ্রা.",
    "মি.গ্রা",
    "মিগ্রা",
    "গ্রাম",
    "গ্রা.",
    "গ্রা",
    "কেজি",
    "মি.লি.",
    "মি.লি",
    "মিলি",
    "লিটার",
    "সেমি",
    "মিমি",
    "মিটার",
    "কিমি",
    "ভোল্ট",
    "ঘণ্টা",
    "টি",
    "টা",
    "পিস",
    "সে.মি.",
    "কি.মি.",
];

/// What a word is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Piece {
    /// A word of letters (or letters and digits), matched by every layer.
    Plain,
    /// A number: digits (ASCII or Bengali), with one decimal part after `.` or `,`.
    Number,
    /// A pattern of counts: numbers joined by `+`, such as `1+0+1`.
    Pattern,
    /// A unit read right after a number.
    Unit,
}

/// The units a lexicon reads: lowercase, longest first, then by character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Units {
    /// Each unit's characters, lowercased one character at a time.
    list: Vec<Vec<char>>,
}

impl Units {
    /// The default units and `extra`, checked.
    pub(crate) fn new(extra: &[&str]) -> Result<Units, NighantuError> {
        if extra.len() > MAX_UNITS {
            return Err(NighantuError::TooManyUnits { units: extra.len() });
        }
        if let Some(bad) = extra.iter().find(|unit| !is_good_unit(unit)) {
            return Err(NighantuError::BadUnit {
                unit: bad.chars().take(MAX_UNIT_CHARS).collect(),
            });
        }
        let mut list: Vec<Vec<char>> = DEFAULT_UNITS
            .iter()
            .chain(extra.iter())
            .map(|unit| lower(unit))
            .collect();
        list.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
        list.dedup();
        Ok(Units { list })
    }

    /// The end of the unit that starts at `at`, if one does and a separator (or the end of the
    /// text) follows it.
    pub(crate) fn at(&self, chars: &[char], at: usize) -> Option<usize> {
        self.list.iter().find_map(|unit| unit_end(chars, at, unit))
    }
}

/// A unit may be given: not empty, at most [`MAX_UNIT_CHARS`], no whitespace, no digit first.
fn is_good_unit(unit: &str) -> bool {
    let first_is_digit = unit.chars().next().is_some_and(is_digit);
    let chars = unit.chars().count();
    chars > 0
        && chars <= MAX_UNIT_CHARS
        && !first_is_digit
        && !unit.chars().any(char::is_whitespace)
}

/// The characters of `text`, each lowercased on its own.
fn lower(text: &str) -> Vec<char> {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// The end of `unit` at `at`, when the text there lowercases to it and a separator follows.
fn unit_end(chars: &[char], at: usize, unit: &[char]) -> Option<usize> {
    let mut lowered: Vec<char> = Vec::with_capacity(unit.len());
    let mut end = at;
    while lowered.len() < unit.len() {
        lowered.extend(chars.get(end)?.to_lowercase());
        end = end.saturating_add(1);
    }
    (lowered == unit && is_boundary(chars, end)).then_some(end)
}

/// True at the end of the text or at a separator.
fn is_boundary(chars: &[char], at: usize) -> bool {
    chars
        .get(at)
        .is_none_or(|character| is_separator(*character))
}

/// An ASCII or a Bengali digit.
pub(crate) fn is_digit(character: char) -> bool {
    character.is_ascii_digit() || ('\u{09E6}'..='\u{09EF}').contains(&character)
}

/// The end of the digits from `at`.
fn digits_end(chars: &[char], at: usize) -> usize {
    let mut end = at;
    while chars.get(end).copied().is_some_and(is_digit) {
        end = end.saturating_add(1);
    }
    end
}

/// True when `chars[at]` is one of `marks` and a digit follows it.
fn joins(chars: &[char], at: usize, marks: &[char]) -> bool {
    chars.get(at).is_some_and(|mark| marks.contains(mark))
        && chars
            .get(at.saturating_add(1))
            .copied()
            .is_some_and(is_digit)
}

/// The number or pattern that starts at `at`, and its end: it must end at a separator, the
/// end of the text, or a unit written straight after it (`500mg`).
pub(crate) fn number_at(chars: &[char], at: usize, units: &Units) -> Option<(usize, Piece)> {
    let mut end = digits_end(chars, at);
    if end == at {
        return None;
    }
    let mut piece = Piece::Number;
    if joins(chars, end, &['+']) {
        piece = Piece::Pattern;
        while joins(chars, end, &['+']) {
            end = digits_end(chars, end.saturating_add(1));
        }
    } else if joins(chars, end, &['.', ',']) {
        end = digits_end(chars, end.saturating_add(1));
    }
    let ends_well = is_boundary(chars, end) || units.at(chars, end).is_some();
    ends_well.then_some((end, piece))
}
