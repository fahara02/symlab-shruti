//! One form for the reference and the hypothesis before they are compared.

use crate::numbers::{canonical_literal, rewrite};

/// What becomes of digits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Digits {
    /// Left as written.
    #[default]
    Keep,
    /// Bengali digits `০`–`৯` become ASCII `0`–`9`.
    Ascii,
    /// ASCII digits `0`–`9` become Bengali `০`–`৯`.
    Bengali,
}

/// What becomes of numbers (see [`Normalisation`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Numbers {
    /// Left as written.
    #[default]
    Keep,
    /// Every number, in digits or in English or Bengali words, becomes its canonical ASCII
    /// digits: "twenty-five", "25", "২৫" and "পঁচিশ" are all `25`.
    Digits,
}

/// How texts are normalised before scoring.
///
/// Always, whatever the settings: zero-width characters (U+200B–U+200D, U+2060, U+FEFF) are
/// dropped, and the Bengali letters with two canonical spellings take the one Unicode NFC
/// gives: `ো` and `ৌ` composed (U+09CB, U+09CC), `ড়` `ঢ়` `য়` as letter + nukta. No other
/// Unicode normalisation is done: a Latin letter and a combining accent stay two characters.
///
/// The steps, for each character in turn: punctuation, digits, lowercase; then whitespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Normaliser {
    /// Lowercase every character (Unicode, one character at a time, with no context).
    pub lowercase: bool,
    /// Strip punctuation: apostrophes (`'`, U+2019, U+02BC) are removed, so "don't" is "dont";
    /// every other mark becomes a space, so "well-known" is two words. Marks are ASCII
    /// punctuation and symbols, `¡ § « ¶ · » ¿`, the danda `।` and double danda `॥`, the
    /// general punctuation U+2010–U+2027 and U+2030–U+205E, and the CJK marks U+3001–U+3003.
    pub strip_punctuation: bool,
    /// Fold every run of whitespace to one space and trim both ends. Words are always split at
    /// whitespace; this changes the text [`Normaliser::normalise`] gives, and so [`crate::cer`].
    pub fold_whitespace: bool,
    /// What becomes of digits.
    pub digits: Digits,
}

impl Default for Normaliser {
    fn default() -> Normaliser {
        Normaliser::new()
    }
}

impl Normaliser {
    /// Lowercase, punctuation stripped, whitespace folded, digits kept.
    #[must_use]
    pub const fn new() -> Normaliser {
        Normaliser {
            lowercase: true,
            strip_punctuation: true,
            fold_whitespace: true,
            digits: Digits::Keep,
        }
    }

    /// Nothing but the fixed steps: the text compared as written.
    #[must_use]
    pub const fn exact() -> Normaliser {
        Normaliser {
            lowercase: false,
            strip_punctuation: false,
            fold_whitespace: false,
            digits: Digits::Keep,
        }
    }

    /// The text as it is scored.
    #[must_use]
    pub fn normalise(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for character in text.chars() {
            self.push(&mut out, character, self.digits);
        }
        self.folded(out)
    }

    /// The text as it is scored, with every digit literal made canonical: Bengali digits as
    /// ASCII, group commas dropped, no leading zeros, no trailing zeros after the point.
    fn normalise_literals(&self, text: &str) -> String {
        let characters: Vec<char> = text.chars().map(ascii_digit).collect();
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        while let Some(&character) = characters.get(at) {
            let run = literal_run(&characters, at);
            if run == at {
                self.push(&mut out, character, Digits::Keep);
                at = at.saturating_add(1);
                continue;
            }
            let digits = characters.get(at..run).unwrap_or(&[]);
            match canonical_literal(&digits.iter().collect::<String>()) {
                Some(canonical) => out.push_str(&canonical),
                None => digits
                    .iter()
                    .for_each(|&each| self.push(&mut out, each, Digits::Keep)),
            }
            at = run;
        }
        self.folded(out)
    }

    /// Pushes one character as the settings say, with `digits` for the digits.
    fn push(&self, out: &mut String, character: char, digits: Digits) {
        if is_zero_width(character) || (self.strip_punctuation && is_apostrophe(character)) {
            return;
        }
        let character = if self.strip_punctuation && is_mark(character) {
            ' '
        } else {
            digit(character, digits)
        };
        if self.lowercase {
            character
                .to_lowercase()
                .for_each(|lower| push_canonical(out, lower));
        } else {
            push_canonical(out, character);
        }
    }

    /// The whitespace folded, when the settings say so.
    fn folded(&self, out: String) -> String {
        if self.fold_whitespace {
            return out.split_whitespace().collect::<Vec<&str>>().join(" ");
        }
        out
    }

    /// The words of the text as it is scored.
    #[must_use]
    pub fn words(&self, text: &str) -> Vec<String> {
        self.normalise(text)
            .split_whitespace()
            .map(String::from)
            .collect()
    }

    /// The settings with the number option.
    #[must_use]
    pub const fn numbers(self, numbers: Numbers) -> Normalisation {
        Normalisation {
            normaliser: self,
            numbers,
        }
    }
}

/// Texts normalised by a [`Normaliser`], then with their numbers rewritten when asked:
/// `Normaliser::new().numbers(Numbers::Digits)`.
///
/// With [`Numbers::Keep`] it is the [`Normaliser`] alone. With [`Numbers::Digits`], before
/// anything else every Bengali digit becomes ASCII (whatever [`Normaliser::digits`] says) and
/// every digit literal is made canonical (group commas dropped, `1,500` and `15,00,000` alike;
/// no leading zeros but `0.5`; no trailing zeros after the point; a run that is not one number,
/// such as `1.2.3` or `1,2`, is left to the other steps); then the normaliser's steps; then
/// every number expression of the words, English or Bengali, becomes its canonical digits,
/// and the text between expressions is kept as it was. Words are matched whole (English ones
/// in any case), so a unit stays: `500km` stays, `পাঁচশ কিলোমিটার` is `500 কিলোমিটার`.
///
/// The rules, the words and the ambiguities are in the crate docs (Numbers).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Normalisation {
    /// The normaliser's steps.
    pub normaliser: Normaliser,
    /// What becomes of numbers.
    pub numbers: Numbers,
}

impl Normalisation {
    /// The text as it is scored.
    #[must_use]
    pub fn normalise(&self, text: &str) -> String {
        match self.numbers {
            Numbers::Keep => self.normaliser.normalise(text),
            Numbers::Digits => rewrite(&self.normaliser.normalise_literals(text)),
        }
    }

    /// The words of the text as it is scored.
    #[must_use]
    pub fn words(&self, text: &str) -> Vec<String> {
        self.normalise(text)
            .split_whitespace()
            .map(String::from)
            .collect()
    }
}

impl From<Normaliser> for Normalisation {
    fn from(normaliser: Normaliser) -> Normalisation {
        normaliser.numbers(Numbers::Keep)
    }
}

/// What the scorers normalise texts with: a [`Normaliser`] or a [`Normalisation`].
pub trait Normalise {
    /// The text as it is scored.
    fn normalise(&self, text: &str) -> String;

    /// The words of the text as it is scored.
    fn words(&self, text: &str) -> Vec<String> {
        self.normalise(text)
            .split_whitespace()
            .map(String::from)
            .collect()
    }
}

impl Normalise for Normaliser {
    fn normalise(&self, text: &str) -> String {
        Normaliser::normalise(self, text)
    }
}

impl Normalise for Normalisation {
    fn normalise(&self, text: &str) -> String {
        Normalisation::normalise(self, text)
    }
}

/// A digit mapped as `digits` says.
fn digit(character: char, digits: Digits) -> char {
    let code = u32::from(character);
    let mapped = match digits {
        Digits::Keep => None,
        Digits::Ascii if (0x09E6..=0x09EF).contains(&code) => code.checked_sub(0x09B6),
        Digits::Bengali if character.is_ascii_digit() => code.checked_add(0x09B6),
        Digits::Ascii | Digits::Bengali => None,
    };
    mapped.and_then(char::from_u32).unwrap_or(character)
}

/// A Bengali digit as ASCII; any other character as it is.
fn ascii_digit(character: char) -> char {
    digit(character, Digits::Ascii)
}

/// The end of the digit literal starting at `at`: ASCII digits, with `,` or `.` between two
/// of them. `at` itself when no digit starts there.
fn literal_run(characters: &[char], at: usize) -> usize {
    let is_digit = |index: usize| characters.get(index).is_some_and(char::is_ascii_digit);
    let mut end = at;
    while is_digit(end)
        || (end > at
            && matches!(characters.get(end), Some(',' | '.'))
            && is_digit(end.saturating_add(1)))
    {
        end = end.saturating_add(1);
    }
    end
}

/// Pushes a character, folding the Bengali letters with two canonical spellings to NFC's.
fn push_canonical(out: &mut String, character: char) {
    match character {
        '\u{09DC}' => out.push_str("\u{09A1}\u{09BC}"),
        '\u{09DD}' => out.push_str("\u{09A2}\u{09BC}"),
        '\u{09DF}' => out.push_str("\u{09AF}\u{09BC}"),
        '\u{09BE}' | '\u{09D7}' if out.ends_with('\u{09C7}') => {
            let _ = out.pop();
            out.push(if character == '\u{09BE}' {
                '\u{09CB}'
            } else {
                '\u{09CC}'
            });
        }
        other => out.push(other),
    }
}

/// An invisible joiner or space that carries nothing to compare.
const fn is_zero_width(character: char) -> bool {
    matches!(character, '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}')
}

/// An apostrophe, removed inside words.
const fn is_apostrophe(character: char) -> bool {
    matches!(character, '\'' | '\u{2019}' | '\u{02BC}')
}

/// A punctuation mark or symbol, which becomes a space.
const fn is_mark(character: char) -> bool {
    character.is_ascii_punctuation()
        || matches!(
            character,
            '\u{00A1}'
                | '\u{00A7}'
                | '\u{00AB}'
                | '\u{00B6}'
                | '\u{00B7}'
                | '\u{00BB}'
                | '\u{00BF}'
                | '\u{0964}'
                | '\u{0965}'
                | '\u{2010}'..='\u{2027}'
                | '\u{2030}'..='\u{205E}'
                | '\u{3001}'..='\u{3003}'
        )
}
