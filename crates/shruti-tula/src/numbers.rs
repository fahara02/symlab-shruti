//! Number expressions rewritten as canonical ASCII digits ([`crate::Numbers::Digits`]).
//!
//! The text has already been normalised (digit literals made canonical by
//! [`canonical_literal`]); here its words are read as tokens ([`crate::number_words`]) and each
//! longest run that forms a number is replaced by its digits. Everything between the runs is
//! kept as it was, byte for byte.

use crate::number_words::{Kind, Token, tokens};

/// The most words (a hyphenated English number and a Bengali hundreds word count as two) one
/// number expression may take with [`crate::Numbers::Digits`]; a longer run is read in parts.
pub const MAX_NUMBER_WORDS: usize = 32;

/// The largest mantissa a [`Value`] may hold (10^20), so every comparison fits a `u128`.
const MAX_MANTISSA: u128 = 100_000_000_000_000_000_000;

/// The most digits after the point a [`Value`] may hold.
const MAX_PLACES: u32 = 12;

/// A decimal number as whole numbers: `mantissa / 10^places`. No floating point anywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Value {
    /// The digits.
    mantissa: u128,
    /// How many of them are after the point.
    places: u32,
}

impl Value {
    /// One half, for `সাড়ে`.
    pub(crate) const HALF: Value = Value::tenths(5);

    /// A number of tenths (`15` is 1.5).
    pub(crate) const fn tenths(number: u128) -> Value {
        Value {
            mantissa: number,
            places: 1,
        }
    }

    /// A whole number.
    pub(crate) const fn whole(number: u128) -> Value {
        Value {
            mantissa: number,
            places: 0,
        }
    }

    /// A value within the bounds, or `None`.
    pub(crate) fn new(mantissa: u128, places: u32) -> Option<Value> {
        (mantissa <= MAX_MANTISSA && places <= MAX_PLACES).then_some(Value { mantissa, places })
    }

    /// The value of a canonical digit literal (`1500`, `0.5`).
    pub(crate) fn parse(literal: &str) -> Option<Value> {
        let (whole, fraction) = literal.split_once('.').unwrap_or((literal, ""));
        let mut mantissa: u128 = 0;
        for character in whole.chars().chain(fraction.chars()) {
            let digit = u128::from(character.to_digit(10)?);
            mantissa = mantissa.checked_mul(10)?.checked_add(digit)?;
            if mantissa > MAX_MANTISSA {
                return None;
            }
        }
        Value::new(mantissa, u32::try_from(fraction.len()).ok()?)
    }

    /// Both mantissas over the same number of places.
    fn aligned(self, other: Value) -> Option<(u128, u128, u32)> {
        let places = self.places.max(other.places);
        let scale = |value: Value| {
            let factor = 10_u128.checked_pow(places.saturating_sub(value.places))?;
            value.mantissa.checked_mul(factor)
        };
        Some((scale(self)?, scale(other)?, places))
    }

    /// The sum, if it is within the bounds.
    pub(crate) fn add(self, other: Value) -> Option<Value> {
        let (left, right, places) = self.aligned(other)?;
        Value::new(left.checked_add(right)?, places)?.trimmed()
    }

    /// This value times `10^exponent`, if it is within the bounds.
    pub(crate) fn shift(self, exponent: u32) -> Option<Value> {
        if self.places >= exponent {
            return Value::new(self.mantissa, self.places.saturating_sub(exponent))?.trimmed();
        }
        let factor = 10_u128.checked_pow(exponent.saturating_sub(self.places))?;
        Value::new(self.mantissa.checked_mul(factor)?, 0)
    }

    /// Whether this value is less than `10^exponent`.
    pub(crate) fn below_power(self, exponent: u32) -> bool {
        Value::whole(1)
            .shift(exponent)
            .and_then(|power| self.aligned(power))
            .is_some_and(|(left, right, _)| left < right)
    }

    /// Whether this value is more than zero and less than `10^exponent`.
    pub(crate) fn counts_below(self, exponent: u32) -> bool {
        self.mantissa > 0 && self.below_power(exponent)
    }

    /// An open part of this value ending before `next`.
    const fn part(self, next: usize) -> Part {
        Part {
            value: self,
            next,
            closed: false,
        }
    }

    /// Whether this value has no fraction.
    pub(crate) fn is_whole(self) -> bool {
        self.trimmed().is_some_and(|value| value.places == 0)
    }

    /// The same value with no trailing zeros after the point.
    fn trimmed(self) -> Option<Value> {
        let mut value = self;
        while value.places > 0 && value.mantissa.checked_rem(10) == Some(0) {
            value.mantissa = value.mantissa.checked_div(10)?;
            value.places = value.places.saturating_sub(1);
        }
        Some(value)
    }

    /// The canonical digits: no leading zeros (but `0.5`), no trailing zeros after the point.
    pub(crate) fn render(self) -> Option<String> {
        let value = self.trimmed()?;
        let power = 10_u128.checked_pow(value.places)?;
        let whole = value.mantissa.checked_div(power)?;
        if value.places == 0 {
            return Some(whole.to_string());
        }
        let fraction = value.mantissa.checked_rem(power)?;
        let width = usize::try_from(value.places).ok()?;
        Some(format!("{whole}.{fraction:0width$}"))
    }
}

/// A canonical digit literal: the integer part without group commas or leading zeros (`0`
/// when nothing is left), the fraction without trailing zeros (and no point when nothing is
/// left). `None` when `run` (ASCII digits, `,` and `.`, each mark between digits) is not one
/// number: two points, or groups that are neither all of three digits (`1,500,000`) nor of two
/// with a last of three (`15,00,000`), or a first group of more than three.
pub(crate) fn canonical_literal(run: &str) -> Option<String> {
    let (whole, fraction) = match run.split_once('.') {
        Some((whole, fraction)) if !fraction.contains(['.', ',']) => (whole, fraction),
        Some(_) => return None,
        None => (run, ""),
    };
    if whole.contains(',') && !grouped(whole) {
        return None;
    }
    let digits: String = whole.chars().filter(char::is_ascii_digit).collect();
    let whole = digits.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() {
        return Some(whole.to_owned());
    }
    Some(format!("{whole}.{fraction}"))
}

/// Whether `whole` is digit groups: a first of one to three, then all of three, or all of two
/// and a last of three.
fn grouped(whole: &str) -> bool {
    let groups: Vec<usize> = whole.split(',').map(str::len).collect();
    let (Some(first), Some(last)) = (groups.first(), groups.last()) else {
        return false;
    };
    let middle = groups.get(1..groups.len().saturating_sub(1)).unwrap_or(&[]);
    let middles_alike =
        middle.iter().all(|&size| size == 2) || middle.iter().all(|&size| size == 3);
    (1..=3).contains(first) && *last == 3 && groups.len() > 1 && middles_alike
}

/// The text with every number expression rewritten as its canonical digits.
pub(crate) fn rewrite(text: &str) -> String {
    let spans = word_spans(text);
    let tokens = tokens(text, &spans);
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        let found = if token.first {
            expression(tokens.get(at..).unwrap_or(&[]))
        } else {
            None
        };
        let Some((digits, taken)) = found else {
            at = at.saturating_add(1);
            continue;
        };
        let last = at.saturating_add(taken).saturating_sub(1);
        let (Some(start), Some(end)) = (
            spans.get(token.word).map(|span| span.0),
            tokens
                .get(last)
                .and_then(|t| spans.get(t.word))
                .map(|span| span.1),
        ) else {
            break;
        };
        out.push_str(text.get(copied..start).unwrap_or(""));
        out.push_str(&digits);
        copied = end;
        at = at.saturating_add(taken);
    }
    out.push_str(text.get(copied..).unwrap_or(""));
    out
}

/// The byte ranges of the words of `text` (split at whitespace).
fn word_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = None;
    for (index, character) in text.char_indices() {
        match (character.is_whitespace(), start) {
            (true, Some(begun)) => {
                spans.push((begun, index));
                start = None;
            }
            (false, None) => start = Some(index),
            (true, None) | (false, Some(_)) => {}
        }
    }
    if let Some(begun) = start {
        spans.push((begun, text.len()));
    }
    spans
}

/// The digits of the longest number expression at the start of `tokens` that ends with a
/// word, and how many tokens it takes; `None` when there is none or an ordinal follows. An
/// expression that would end inside a word (`একশো একশত` read as 101 and a hundred) is read
/// again without that word.
fn expression(tokens: &[Token]) -> Option<(String, usize)> {
    if tokens.first()?.kind == Kind::Other {
        return None;
    }
    let kinds: Vec<Kind> = tokens
        .iter()
        .take(MAX_NUMBER_WORDS)
        .map(|token| token.kind)
        .collect();
    let mut limit = kinds.len();
    loop {
        let (value, taken) = Grammar(kinds.get(..limit)?).expression()?;
        let last = taken.checked_sub(1)?;
        if tokens.get(last)?.last {
            let follower = tokens.get(taken).map(|token| token.kind);
            return (follower != Some(Kind::Ordinal)).then_some((value.render()?, taken));
        }
        limit = (0..=last)
            .rev()
            .find(|&at| tokens.get(at).is_some_and(|token| token.first))?;
    }
}

/// A part of an expression: its value, the token after it, and whether nothing but a scale
/// word may follow it (a half, a fraction word or a decimal ends the expression).
#[derive(Clone, Copy)]
struct Part {
    value: Value,
    next: usize,
    closed: bool,
}

/// The grammar of number expressions over a window of token kinds.
struct Grammar<'kinds>(&'kinds [Kind]);

impl Grammar<'_> {
    fn kind(&self, at: usize) -> Option<Kind> {
        self.0.get(at).copied()
    }

    fn is(&self, at: usize, kind: Kind) -> bool {
        self.kind(at) == Some(kind)
    }

    /// A word of 1–99 (English tens and a unit together) or a digit literal.
    fn small(&self, at: usize) -> Option<(Value, usize)> {
        let next = at.saturating_add(1);
        if let Some(Kind::Tens(tens)) = self.kind(at) {
            if let Some(Kind::Unit(unit)) = self.kind(next) {
                let sum = u128::from(tens).saturating_add(u128::from(unit));
                return Some((Value::whole(sum), next.saturating_add(1)));
            }
            return Some((Value::whole(u128::from(tens)), next));
        }
        Some((self.kind(at)?.small()?, next))
    }

    /// A count: a small number, `সাড়ে` and a small number, or `দেড়` / `আড়াই`.
    fn count(&self, at: usize) -> Option<Part> {
        let next = at.saturating_add(1);
        let kind = self.kind(at)?;
        let (value, next, half) = if kind == Kind::Half {
            let (value, after) = self.small(next)?;
            (value.add(Value::HALF)?, after, true)
        } else if let Kind::Fraction(value) = kind {
            (value, next, true)
        } else {
            let (value, after) = self.small(at)?;
            (value, after, false)
        };
        let closed = half || !value.is_whole();
        Some(Part {
            value,
            next,
            closed,
        })
    }

    /// The whole number 1–99 after a hundred (`and` before it allowed).
    fn after_hundred(&self, at: usize) -> Option<(Value, usize)> {
        let at = if self.is(at, Kind::And) {
            at.saturating_add(1)
        } else {
            at
        };
        let (value, next) = self.small(at)?;
        (value.is_whole() && value.counts_below(2)).then_some((value, next))
    }

    /// The start of a group: `a` before `hundred` (100) or a scale word (1), or a count; and
    /// whether it already took a hundred.
    fn opening(&self, at: usize) -> Option<(Part, bool)> {
        if !self.is(at, Kind::A) {
            return Some((self.count(at)?, false));
        }
        let next = at.saturating_add(1);
        if self.is(next, Kind::Hundred) {
            let value = Value::whole(100);
            let next = next.saturating_add(1);
            return Some((value.part(next), true));
        }
        matches!(self.kind(next), Some(Kind::Scale(_)))
            .then_some((Value::whole(1).part(next), false))
    }

    /// A group: a count (or `a`), times a hundred and plus 1–99 when said, and a decimal part.
    fn group(&self, at: usize) -> Option<Part> {
        let (mut part, mut hundreds) = self.opening(at)?;
        if !hundreds && self.is(part.next, Kind::Hundred) && part.value.counts_below(2) {
            part.value = part.value.shift(2)?;
            part.next = part.next.saturating_add(1);
            hundreds = true;
        }
        if part.closed {
            return Some(part);
        }
        let rest = hundreds.then(|| self.after_hundred(part.next)).flatten();
        if let Some((rest, after)) = rest {
            part.value = part.value.add(rest)?;
            part.next = after;
        }
        if let Some((fraction, after)) = self.decimal(part.next) {
            part.value = part.value.add(fraction)?;
            part.next = after;
            part.closed = true;
        }
        Some(part)
    }

    /// `point` / `দশমিক` and the digits after it: digit words, or whole words of 10–99 read
    /// as their two digits.
    fn decimal(&self, at: usize) -> Option<(Value, usize)> {
        if !self.is(at, Kind::Point) {
            return None;
        }
        let mut digits = String::new();
        let mut next = at.saturating_add(1);
        while let Some(kind) = self.kind(next) {
            match kind.digits() {
                Some(more) => digits.push_str(&more),
                None => break,
            }
            next = next.saturating_add(1);
        }
        if digits.is_empty() {
            return None;
        }
        let places = u32::try_from(digits.len()).ok()?;
        let mantissa = Value::parse(&digits)?.mantissa;
        Some((Value::new(mantissa, places)?, next))
    }

    /// The scale word after `part`, when the part may count it: more than zero, below 1000
    /// for the first scale word, and below the scale word before when there is one.
    fn scale_after(&self, part: Part, previous: Option<u32>) -> Option<u32> {
        let Some(Kind::Scale(exponent)) = self.kind(part.next) else {
            return None;
        };
        let fits = match previous {
            None => part.value.counts_below(3),
            Some(above) => {
                exponent < above && part.value.counts_below(above.saturating_sub(exponent))
            }
        };
        fits.then_some(exponent)
    }

    /// The longest expression at the start: `zero` (with a decimal part), or groups each
    /// times a scale word smaller than the one before, then a last group below it.
    fn expression(&self) -> Option<(Value, usize)> {
        if self.is(0, Kind::Zero) {
            return Some(self.decimal(1).unwrap_or((Value::whole(0), 1)));
        }
        let mut total = Value::whole(0);
        let mut previous: Option<u32> = None;
        let mut at = 0;
        let mut taken = 0;
        while let Some(part) = self.group(at) {
            let Some(exponent) = self.scale_after(part, previous) else {
                if previous.is_none_or(|above| part.value.below_power(above)) {
                    total = total.add(part.value)?;
                    taken = part.next;
                }
                break;
            };
            total = total.add(part.value.shift(exponent)?)?;
            previous = Some(exponent);
            taken = part.next.saturating_add(1);
            if part.closed {
                break;
            }
            at = if self.is(taken, Kind::And) {
                taken.saturating_add(1)
            } else {
                taken
            };
        }
        (taken > 0).then_some((total, taken))
    }
}
