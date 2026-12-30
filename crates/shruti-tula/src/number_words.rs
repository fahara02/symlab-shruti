//! The words of numbers, English and Bengali, and the tokens a normalised text is read as.

use crate::numbers::Value;

/// What a token is to the grammar of numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `zero`, `শূন্য`.
    Zero,
    /// English `one`–`nine`: may follow a tens word.
    Unit(u8),
    /// English `twenty`–`ninety`: may take a unit.
    Tens(u8),
    /// A word of 1–99 that takes nothing more: English `ten`–`nineteen`, every Bengali word.
    Whole(u8),
    /// `সাড়ে`: and a half, before a number.
    Half,
    /// `দেড়` (1.5) and `আড়াই` (2.5).
    Fraction(Value),
    /// A digit literal, already canonical.
    Number(Value),
    /// `hundred`, `শ`, `শো`, `শত`.
    Hundred,
    /// A power of ten: `thousand` / `হাজার` (3), `lakh` / `লাখ` / `লক্ষ` (5), `million` (6),
    /// `crore` / `কোটি` (7), `billion` (9).
    Scale(u32),
    /// `point`, `দশমিক`.
    Point,
    /// English `and`, inside an expression only.
    And,
    /// English `a`, before `hundred` or a scale word only.
    A,
    /// An English ordinal word: the number before it is left as words.
    Ordinal,
    /// Any other word.
    Other,
}

impl Kind {
    /// The value of a word or literal that is a small number on its own.
    pub(crate) fn small(self) -> Option<Value> {
        match self {
            Kind::Unit(number) | Kind::Whole(number) => Some(Value::whole(number.into())),
            Kind::Number(value) => Some(value),
            Kind::Zero
            | Kind::Tens(_)
            | Kind::Half
            | Kind::Fraction(_)
            | Kind::Hundred
            | Kind::Scale(_)
            | Kind::Point
            | Kind::And
            | Kind::A
            | Kind::Ordinal
            | Kind::Other => None,
        }
    }

    /// The digits a word gives after the point.
    pub(crate) fn digits(self) -> Option<String> {
        match self {
            Kind::Zero => Some("0".to_owned()),
            Kind::Unit(number) | Kind::Whole(number) => Some(number.to_string()),
            Kind::Tens(_)
            | Kind::Half
            | Kind::Fraction(_)
            | Kind::Number(_)
            | Kind::Hundred
            | Kind::Scale(_)
            | Kind::Point
            | Kind::And
            | Kind::A
            | Kind::Ordinal
            | Kind::Other => None,
        }
    }

    /// Whether a part of a hyphenated English word may be read as a number.
    const fn joins(self) -> bool {
        matches!(
            self,
            Kind::Zero | Kind::Unit(_) | Kind::Tens(_) | Kind::Whole(_) | Kind::Hundred
        )
    }
}

/// One token: a word, or a part of one (`twenty-five`, `পাঁচশ`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Token {
    /// What it is.
    pub(crate) kind: Kind,
    /// The index of its word.
    pub(crate) word: usize,
    /// Whether it begins its word.
    pub(crate) first: bool,
    /// Whether it ends its word.
    pub(crate) last: bool,
}

/// The tokens of the words of `text` at `spans`.
pub(crate) fn tokens(text: &str, spans: &[(usize, usize)]) -> Vec<Token> {
    let mut tokens = Vec::with_capacity(spans.len());
    for (word, &(start, end)) in spans.iter().enumerate() {
        let kinds = classify(text.get(start..end).unwrap_or(""));
        let count = kinds.len();
        for (index, kind) in kinds.into_iter().enumerate() {
            tokens.push(Token {
                kind,
                word,
                first: index == 0,
                last: index.saturating_add(1) == count,
            });
        }
    }
    tokens
}

/// The longest digit literal read as a number, in characters.
const MAX_LITERAL: usize = 24;

/// What one word is: a literal, an English or Bengali number word, a hyphenated English
/// number (`twenty-five`), a Bengali hundreds word (`পাঁচশ`, `দুশো`, `একশত`), or other.
fn classify(word: &str) -> Vec<Kind> {
    if let Some(value) = literal(word) {
        return vec![Kind::Number(value)];
    }
    if word.is_ascii() {
        let lower = word.to_ascii_lowercase();
        if let Some(kind) = english(&lower) {
            return vec![kind];
        }
        let parts: Option<Vec<Kind>> = lower
            .split('-')
            .map(|part| english(part).filter(|kind| kind.joins()))
            .collect();
        return match parts {
            Some(kinds) if kinds.len() > 1 => kinds,
            Some(_) | None => vec![Kind::Other],
        };
    }
    if let Some(kind) = bengali(word) {
        return vec![kind];
    }
    for suffix in ["শত", "শো", "শ"] {
        let count = word
            .strip_suffix(suffix)
            .filter(|prefix| !prefix.is_empty())
            .and_then(bengali_count);
        if let Some(count) = count {
            return vec![count, Kind::Hundred];
        }
    }
    vec![Kind::Other]
}

/// A word that is a canonical digit literal (`1500`, `2.5`).
fn literal(word: &str) -> Option<Value> {
    let points = word.chars().filter(|&character| character == '.').count();
    let digits_only = word
        .chars()
        .all(|character| character.is_ascii_digit() || character == '.');
    let ends = word.starts_with(|c: char| c.is_ascii_digit())
        && word.ends_with(|c: char| c.is_ascii_digit());
    if !digits_only || !ends || points > 1 || word.len() > MAX_LITERAL {
        return None;
    }
    Value::parse(word)
}

/// The count before a Bengali hundreds suffix: 1–99, `দেড়`, `আড়াই`, or the short `ছ`, `ন`.
fn bengali_count(prefix: &str) -> Option<Kind> {
    match prefix {
        "ছ" => return Some(Kind::Whole(6)),
        "ন" => return Some(Kind::Whole(9)),
        _ => {}
    }
    bengali(prefix).filter(|kind| matches!(kind, Kind::Whole(_) | Kind::Fraction(_)))
}

/// An English number word (lowercase).
fn english(word: &str) -> Option<Kind> {
    if let Some(at) = ENGLISH_UNITS.iter().position(|&unit| unit == word) {
        return Some(match u8::try_from(at).ok()? {
            0 => Kind::Zero,
            number @ 1..=9 => Kind::Unit(number),
            number => Kind::Whole(number),
        });
    }
    if let Some(at) = ENGLISH_TENS.iter().position(|&tens| tens == word) {
        let tens = u8::try_from(at).ok()?.checked_add(2)?.checked_mul(10)?;
        return Some(Kind::Tens(tens));
    }
    if ENGLISH_ORDINALS.contains(&word) {
        return Some(Kind::Ordinal);
    }
    Some(match word {
        "hundred" => Kind::Hundred,
        "thousand" => Kind::Scale(3),
        "lakh" => Kind::Scale(5),
        "million" => Kind::Scale(6),
        "crore" => Kind::Scale(7),
        "billion" => Kind::Scale(9),
        "point" => Kind::Point,
        "and" => Kind::And,
        "a" => Kind::A,
        _ => return None,
    })
}

/// A Bengali number word (canonical spelling, as the normaliser leaves it).
fn bengali(word: &str) -> Option<Kind> {
    if let Some(&(_, number)) = BENGALI_NUMBERS
        .iter()
        .find(|(spelling, _)| *spelling == word)
    {
        return Some(if number == 0 {
            Kind::Zero
        } else {
            Kind::Whole(number)
        });
    }
    BENGALI_OTHERS
        .iter()
        .find(|(spelling, _)| *spelling == word)
        .map(|&(_, kind)| kind)
}

/// English `zero`–`nineteen`, at their values.
const ENGLISH_UNITS: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];

/// English `twenty`–`ninety`.
const ENGLISH_TENS: [&str; 8] = [
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

/// English ordinals (not `second`, which is also a unit of time).
const ENGLISH_ORDINALS: [&str; 30] = [
    "first",
    "third",
    "fourth",
    "fifth",
    "sixth",
    "seventh",
    "eighth",
    "ninth",
    "tenth",
    "eleventh",
    "twelfth",
    "thirteenth",
    "fourteenth",
    "fifteenth",
    "sixteenth",
    "seventeenth",
    "eighteenth",
    "nineteenth",
    "twentieth",
    "thirtieth",
    "fortieth",
    "fiftieth",
    "sixtieth",
    "seventieth",
    "eightieth",
    "ninetieth",
    "hundredth",
    "thousandth",
    "millionth",
    "billionth",
];

/// The Bengali words other than 0–99.
const BENGALI_OTHERS: [(&str, Kind); 11] = [
    ("সা\u{09A1}\u{09BC}ে", Kind::Half),
    ("দে\u{09A1}\u{09BC}", Kind::Fraction(Value::tenths(15))),
    ("আ\u{09A1}\u{09BC}াই", Kind::Fraction(Value::tenths(25))),
    ("শ", Kind::Hundred),
    ("শো", Kind::Hundred),
    ("শত", Kind::Hundred),
    ("হাজার", Kind::Scale(3)),
    ("লাখ", Kind::Scale(5)),
    ("লক্ষ", Kind::Scale(5)),
    ("কোটি", Kind::Scale(7)),
    ("দশমিক", Kind::Point),
];

/// The Bengali words for 0–99, each standard spelling first and then its common variants, in
/// the canonical spelling the normaliser gives (`য়` `ড়` as letter + nukta).
const BENGALI_NUMBERS: [(&str, u8); 136] = [
    ("শূন্য", 0),
    ("শুন্য", 0),
    ("এক", 1),
    ("দুই", 2),
    ("দু", 2),
    ("তিন", 3),
    ("চার", 4),
    ("পাঁচ", 5),
    ("ছয়", 6),
    ("সাত", 7),
    ("আট", 8),
    ("নয়", 9),
    ("দশ", 10),
    ("এগারো", 11),
    ("এগার", 11),
    ("বারো", 12),
    ("বার", 12),
    ("তেরো", 13),
    ("তের", 13),
    ("চোদ্দো", 14),
    ("চৌদ্দ", 14),
    ("চোদ্দ", 14),
    ("পনেরো", 15),
    ("পনের", 15),
    ("ষোলো", 16),
    ("ষোল", 16),
    ("সতেরো", 17),
    ("সতের", 17),
    ("আঠারো", 18),
    ("আঠার", 18),
    ("উনিশ", 19),
    ("ঊনিশ", 19),
    ("বিশ", 20),
    ("কুড়ি", 20),
    ("একুশ", 21),
    ("বাইশ", 22),
    ("তেইশ", 23),
    ("চব্বিশ", 24),
    ("পঁচিশ", 25),
    ("পচিশ", 25),
    ("ছাব্বিশ", 26),
    ("সাতাশ", 27),
    ("আটাশ", 28),
    ("উনত্রিশ", 29),
    ("ঊনত্রিশ", 29),
    ("ত্রিশ", 30),
    ("তিরিশ", 30),
    ("একত্রিশ", 31),
    ("বত্রিশ", 32),
    ("তেত্রিশ", 33),
    ("চৌত্রিশ", 34),
    ("চৌঁত্রিশ", 34),
    ("পঁয়ত্রিশ", 35),
    ("পয়ত্রিশ", 35),
    ("ছত্রিশ", 36),
    ("সাঁইত্রিশ", 37),
    ("সাইত্রিশ", 37),
    ("আটত্রিশ", 38),
    ("উনচল্লিশ", 39),
    ("ঊনচল্লিশ", 39),
    ("চল্লিশ", 40),
    ("একচল্লিশ", 41),
    ("বিয়াল্লিশ", 42),
    ("বেয়াল্লিশ", 42),
    ("তেতাল্লিশ", 43),
    ("চুয়াল্লিশ", 44),
    ("পঁয়তাল্লিশ", 45),
    ("পয়তাল্লিশ", 45),
    ("ছেচল্লিশ", 46),
    ("ছচল্লিশ", 46),
    ("সাতচল্লিশ", 47),
    ("আটচল্লিশ", 48),
    ("উনপঞ্চাশ", 49),
    ("ঊনপঞ্চাশ", 49),
    ("পঞ্চাশ", 50),
    ("একান্ন", 51),
    ("বাহান্ন", 52),
    ("বায়ান্ন", 52),
    ("তিপ্পান্ন", 53),
    ("চুয়ান্ন", 54),
    ("পঞ্চান্ন", 55),
    ("ছাপ্পান্ন", 56),
    ("সাতান্ন", 57),
    ("আটান্ন", 58),
    ("উনষাট", 59),
    ("ঊনষাট", 59),
    ("ষাট", 60),
    ("একষট্টি", 61),
    ("বাষট্টি", 62),
    ("তেষট্টি", 63),
    ("চৌষট্টি", 64),
    ("পঁয়ষট্টি", 65),
    ("পয়ষট্টি", 65),
    ("ছেষট্টি", 66),
    ("সাতষট্টি", 67),
    ("আটষট্টি", 68),
    ("উনসত্তর", 69),
    ("ঊনসত্তর", 69),
    ("সত্তর", 70),
    ("একাত্তর", 71),
    ("বাহাত্তর", 72),
    ("বাহাত্তোর", 72),
    ("তিয়াত্তর", 73),
    ("চুয়াত্তর", 74),
    ("পঁচাত্তর", 75),
    ("পচাত্তর", 75),
    ("ছিয়াত্তর", 76),
    ("সাতাত্তর", 77),
    ("আটাত্তর", 78),
    ("উনআশি", 79),
    ("ঊনআশি", 79),
    ("উনাশি", 79),
    ("আশি", 80),
    ("একাশি", 81),
    ("বিরাশি", 82),
    ("তিরাশি", 83),
    ("চুরাশি", 84),
    ("পঁচাশি", 85),
    ("পচাশি", 85),
    ("ছিয়াশি", 86),
    ("সাতাশি", 87),
    ("অষ্টাশি", 88),
    ("আটাশি", 88),
    ("উননব্বই", 89),
    ("ঊননব্বই", 89),
    ("নব্বই", 90),
    ("একানব্বই", 91),
    ("বিরানব্বই", 92),
    ("তিরানব্বই", 93),
    ("চুরানব্বই", 94),
    ("পঁচানব্বই", 95),
    ("পচানব্বই", 95),
    ("ছিয়ানব্বই", 96),
    ("সাতানব্বই", 97),
    ("আটানব্বই", 98),
    ("নিরানব্বই", 99),
];

#[cfg(test)]
mod tests {
    use super::{BENGALI_NUMBERS, BENGALI_OTHERS};
    use crate::Normaliser;

    #[test]
    fn every_bengali_word_is_in_the_spelling_the_normaliser_gives() {
        let spellings = BENGALI_NUMBERS
            .iter()
            .map(|(spelling, _)| *spelling)
            .chain(BENGALI_OTHERS.iter().map(|(spelling, _)| *spelling));
        for spelling in spellings {
            assert_eq!(Normaliser::new().normalise(spelling), spelling);
        }
    }

    #[test]
    fn every_value_from_0_to_99_has_a_bengali_word() {
        for value in 0..100_u8 {
            assert!(BENGALI_NUMBERS.iter().any(|(_, number)| *number == value));
        }
    }
}
