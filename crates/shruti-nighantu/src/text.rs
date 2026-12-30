//! The words of a text with their places, and the forms they are compared in.

use shruti_tula::{Digits, Normaliser};

use crate::quantity::{self, Piece, Units};
use crate::sound::{sound_key, transliterate};

/// Marks become spaces, nothing else changes: tells a separator from a letter.
const SEPARATOR: Normaliser = Normaliser {
    lowercase: false,
    strip_punctuation: true,
    fold_whitespace: false,
    digits: Digits::Keep,
};

/// The written form: zero-width characters dropped, Bengali spellings folded.
const WRITTEN: Normaliser = Normaliser::exact();

/// The folded form, before the Latin diacritics are made plain.
const FOLDED: Normaliser = Normaliser {
    lowercase: true,
    strip_punctuation: true,
    fold_whitespace: true,
    digits: Digits::Ascii,
};

/// Latin letters with diacritics (lowercase) and their plain spellings.
const LATIN_FOLDS: [(&str, &str); 28] = [
    ("àáâãäåāăą", "a"),
    ("çćĉċč", "c"),
    ("ďđ", "d"),
    ("èéêëēĕėęě", "e"),
    ("ĝğġģ", "g"),
    ("ĥħ", "h"),
    ("ìíîïĩīĭįı", "i"),
    ("ĵ", "j"),
    ("ķ", "k"),
    ("ĺļľŀł", "l"),
    ("ñńņňŉ", "n"),
    ("òóôõöøōŏő", "o"),
    ("ŕŗř", "r"),
    ("śŝşš", "s"),
    ("ţťŧ", "t"),
    ("ùúûüũūŭůűų", "u"),
    ("ŵ", "w"),
    ("ýÿŷ", "y"),
    ("źżž", "z"),
    ("ß", "ss"),
    ("æ", "ae"),
    ("œ", "oe"),
    ("þ", "th"),
    ("ð", "d"),
    ("ǎ", "a"),
    ("ǐ", "i"),
    ("ǒ", "o"),
    ("ǔ", "u"),
];

/// One unit of the edit distance: a character and up to two combining marks after it, the rest
/// `'\0'`.
pub(crate) type Unit = [char; 3];

/// One word of a text.
#[derive(Clone, Debug)]
pub(crate) struct Word {
    /// Its first character in the original text.
    pub(crate) start: usize,
    /// The character after its last.
    pub(crate) end: usize,
    /// The written form.
    pub(crate) written: String,
    /// The folded form.
    pub(crate) folded: String,
    /// What it is.
    pub(crate) piece: Piece,
}

/// Marks a number, pattern or unit inside a folded run, so `2 5` is not `25`.
const FIXED_MARK: char = '\u{1F}';

/// A run of words (a spelling of a term, or a window of a text) in every form it is compared
/// in. Numbers, patterns and units are *fixed*: they count for the exact and folded layers,
/// and the other layers compare them exactly and only the plain words loosely.
#[derive(Clone, Debug)]
pub(crate) struct Forms {
    /// The written words, joined by one space.
    pub(crate) written: String,
    /// The folded words, joined with nothing between them, each fixed word between marks.
    pub(crate) folded: String,
    /// The folded fixed words, in order.
    pub(crate) fixed: Vec<String>,
    /// The units of the plain words' folded form.
    pub(crate) units: Vec<Unit>,
    /// The sketch of the units.
    pub(crate) signature: u64,
    /// The sound key of the plain words' folded form.
    pub(crate) key: String,
    /// The Latin spelling of the plain words' folded form.
    pub(crate) latin: String,
    /// True when the plain words have Bengali letters.
    pub(crate) bengali: bool,
}

impl Forms {
    /// The forms of a run of words.
    pub(crate) fn of(run: &[Word]) -> Forms {
        let written: Vec<&str> = run.iter().map(|word| word.written.as_str()).collect();
        let mut folded = String::new();
        let mut fixed = Vec::new();
        let mut plain = String::new();
        for word in run {
            if word.piece == Piece::Plain {
                folded.push_str(&word.folded);
                plain.push_str(&word.folded);
            } else {
                folded.extend([FIXED_MARK].into_iter().chain(word.folded.chars()));
                folded.push(FIXED_MARK);
                fixed.push(word.folded.clone());
            }
        }
        let units = units(&plain);
        Forms {
            written: written.join(" "),
            folded,
            fixed,
            signature: signature(&units),
            units,
            key: sound_key(&plain),
            latin: transliterate(&plain),
            bengali: has_bengali(&plain),
        }
    }
}

/// The words of `text`, in order: numbers, patterns and the units right after a number read
/// first (see [`quantity::number_at`]), then plain words between separators; a piece that
/// folds to nothing (only apostrophes or zero-width characters) is no word.
pub(crate) fn words(text: &str, units: &Units) -> Vec<Word> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut at = 0_usize;
    while let Some(character) = chars.get(at) {
        at = if is_separator(*character) {
            at.saturating_add(1)
        } else {
            read_from(&chars, at, units, &mut found)
        };
    }
    found
}

/// Reads the word (or the number and its unit) that starts at `at`; gives where it stops.
fn read_from(chars: &[char], at: usize, units: &Units, found: &mut Vec<Word>) -> usize {
    if let Some((end, piece)) = quantity::number_at(chars, at, units) {
        push_word(found, chars, (at, end), piece);
        let mut next = end;
        while chars
            .get(next)
            .is_some_and(|character| character.is_whitespace())
        {
            next = next.saturating_add(1);
        }
        return match units.at(chars, next) {
            Some(unit_end) => {
                push_word(found, chars, (next, unit_end), Piece::Unit);
                unit_end
            }
            None => end,
        };
    }
    let mut end = at;
    while chars
        .get(end)
        .is_some_and(|character| !is_separator(*character))
    {
        end = end.saturating_add(1);
    }
    push_word(found, chars, (at, end), Piece::Plain);
    end
}

/// Adds the word of `chars[start..end]`, unless it folds to nothing.
fn push_word(found: &mut Vec<Word>, chars: &[char], (start, end): (usize, usize), piece: Piece) {
    let text: String = chars.get(start..end).unwrap_or_default().iter().collect();
    let written = WRITTEN.normalise(&text);
    let folded = if piece == Piece::Plain {
        fold(&text)
    } else {
        fold_fixed(&written)
    };
    if folded.is_empty() {
        return;
    }
    found.push(Word {
        start,
        end,
        written,
        folded,
        piece,
    });
}

/// The folded form of a number, pattern or unit: digits made ASCII, each character
/// lowercased.
fn fold_fixed(written: &str) -> String {
    written
        .chars()
        .map(|character| {
            let ascii = u32::from(character)
                .checked_sub(0x09B6)
                .and_then(char::from_u32);
            if quantity::is_digit(character) && !character.is_ascii_digit() {
                ascii.unwrap_or(character)
            } else {
                character
            }
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whitespace, or a mark that shruti-tula makes a space.
pub(crate) fn is_separator(character: char) -> bool {
    if character.is_whitespace() {
        return true;
    }
    let mut buffer = [0_u8; 4];
    SEPARATOR.normalise(character.encode_utf8(&mut buffer)) == " "
}

/// The folded form of a word (no separators in it).
fn fold(piece: &str) -> String {
    let mut out = String::with_capacity(piece.len());
    for character in FOLDED.normalise(piece).chars() {
        if ('\u{0300}'..='\u{036F}').contains(&character) {
            continue;
        }
        match LATIN_FOLDS
            .iter()
            .find(|(from, _)| from.contains(character))
        {
            Some((_, plain)) => out.push_str(plain),
            None => out.push(character),
        }
    }
    out
}

/// A Bengali sign that belongs to the letter before it.
const fn is_bengali_mark(character: char) -> bool {
    matches!(
        character,
        '\u{0981}'..='\u{0983}'
            | '\u{09BC}'
            | '\u{09BE}'..='\u{09CD}'
            | '\u{09D7}'
            | '\u{09E2}'..='\u{09E3}'
    )
}

/// True when `text` has a character of the Bengali block.
fn has_bengali(text: &str) -> bool {
    text.chars()
        .any(|character| ('\u{0980}'..='\u{09FF}').contains(&character))
}

/// The units of a folded text. A mark with no letter before it is a unit of its own.
fn units(folded: &str) -> Vec<Unit> {
    let mut found: Vec<Unit> = Vec::with_capacity(folded.len());
    let mut marks = 0_usize;
    for character in folded.chars() {
        if is_bengali_mark(character) {
            if let Some(unit) = found.last_mut() {
                marks = marks.saturating_add(1);
                if let Some(slot) = unit.get_mut(marks) {
                    *slot = character;
                }
                continue;
            }
        }
        found.push([character, '\0', '\0']);
        marks = 0;
    }
    found
}

/// The 64-bit sketch of which units a text holds: one bit for each unit, by a fixed hash.
fn signature(units: &[Unit]) -> u64 {
    units.iter().fold(0_u64, |bits, unit| {
        let [first, second, third] = unit.map(u32::from);
        let hash = first ^ second.rotate_left(7) ^ third.rotate_left(14);
        bits | 1_u64.checked_shl(hash & 63).unwrap_or(0)
    })
}
