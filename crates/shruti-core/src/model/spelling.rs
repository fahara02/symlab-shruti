//! Spellings that differ while the word stays the same, for comparing two hearings: decimal
//! digits of every script ("১২" and "12"), the two ways Unicode writes some Bengali and
//! Devanagari letters (one sign, or a letter and its dot below), and the joiners that change how
//! letters are drawn but not which letters they are.

/// The zero of every run of ten decimal digits (Unicode general category Nd, up to Unicode
/// 16.0), in increasing order. Each run holds the digits zero to nine one after the other.
const DIGIT_ZEROS: [u32; 76] = [
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6,
    0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80,
    0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10, 0x104A0, 0x10D30, 0x10D40, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450,
    0x114D0, 0x11650, 0x116C0, 0x116D0, 0x116DA, 0x11730, 0x118E0, 0x11950, 0x11BF0, 0x11C50,
    0x11D50, 0x11DA0, 0x11F50, 0x16130, 0x16A60, 0x16AC0, 0x16B50, 0x16D70, 0x1CCF0, 0x1D7CE,
    0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E5F1, 0x1E950, 0x1FBF0,
];

/// The digits in a run.
const RUN: u32 = 10;

/// Letters Unicode may write as one sign or as two: the two signs and the one. Bengali o and au
/// signs, Bengali rra, rha and yya, and the Devanagari letters with a nukta. The one sign is
/// kept, so that a word never ends in a dot below that trimming would take away.
const ONE_SIGN_FORMS: [(char, char, char); 16] = [
    ('\u{09C7}', '\u{09BE}', '\u{09CB}'),
    ('\u{09C7}', '\u{09D7}', '\u{09CC}'),
    ('\u{09A1}', '\u{09BC}', '\u{09DC}'),
    ('\u{09A2}', '\u{09BC}', '\u{09DD}'),
    ('\u{09AF}', '\u{09BC}', '\u{09DF}'),
    ('\u{0928}', '\u{093C}', '\u{0929}'),
    ('\u{0930}', '\u{093C}', '\u{0931}'),
    ('\u{0933}', '\u{093C}', '\u{0934}'),
    ('\u{0915}', '\u{093C}', '\u{0958}'),
    ('\u{0916}', '\u{093C}', '\u{0959}'),
    ('\u{0917}', '\u{093C}', '\u{095A}'),
    ('\u{091C}', '\u{093C}', '\u{095B}'),
    ('\u{0921}', '\u{093C}', '\u{095C}'),
    ('\u{0922}', '\u{093C}', '\u{095D}'),
    ('\u{092B}', '\u{093C}', '\u{095E}'),
    ('\u{092F}', '\u{093C}', '\u{095F}'),
];

/// The old way to write the Bengali khanda ta: ta, virama and a zero width joiner.
const OLD_KHANDA_TA: &str = "\u{09A4}\u{09CD}\u{200D}";
/// The Bengali khanda ta.
const KHANDA_TA: &str = "\u{09CE}";
/// Joiners that change how letters are drawn, not which letters they are.
const JOINERS: [char; 2] = ['\u{200C}', '\u{200D}'];

/// The value of a decimal digit of any script, 0 to 9; `None` for any other letter.
#[must_use]
pub fn digit_value(letter: char) -> Option<u32> {
    let code = u32::from(letter);
    let after = DIGIT_ZEROS.partition_point(|zero| *zero <= code);
    let zero = DIGIT_ZEROS.get(after.checked_sub(1)?)?;
    code.checked_sub(*zero).filter(|value| *value < RUN)
}

/// True when the letter is the zero of a run of decimal digits.
#[must_use]
pub fn is_digit_zero(letter: char) -> bool {
    DIGIT_ZEROS.binary_search(&u32::from(letter)).is_ok()
}

/// The text with every decimal digit written in the run that starts at `zero`; other letters as
/// they are. A `zero` that starts no run changes nothing.
#[must_use]
pub fn written_with(text: &str, zero: char) -> String {
    if !is_digit_zero(zero) {
        return text.to_owned();
    }
    let digit = |value: u32| char::from_u32(u32::from(zero).checked_add(value)?);
    text.chars()
        .map(|letter| digit_value(letter).and_then(digit).unwrap_or(letter))
        .collect()
}

/// A word in the one spelling it is compared in: digits as ASCII digits, a letter written as two
/// signs as its one sign, the old khanda ta as the new, and no joiners.
#[must_use]
pub fn folded(word: &str) -> String {
    let word = word.replace(OLD_KHANDA_TA, KHANDA_TA);
    let letters: Vec<char> = word
        .chars()
        .filter(|letter| !JOINERS.contains(letter))
        .collect();
    let mut out = String::with_capacity(word.len());
    let mut rest = letters.as_slice();
    while let Some((letter, after)) = rest.split_first() {
        let next = after.first();
        let one = ONE_SIGN_FORMS
            .iter()
            .find(|(first, second, _)| first == letter && Some(second) == next);
        rest = match one {
            Some((_, _, one)) => {
                out.push(*one);
                after.get(1..).unwrap_or_default()
            }
            None => {
                let digit = digit_value(*letter).and_then(|value| char::from_digit(value, RUN));
                out.push(digit.unwrap_or(*letter));
                after
            }
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{DIGIT_ZEROS, RUN, digit_value, folded, written_with};

    // covers: REQ-DOUBT-013
    #[test]
    fn every_run_is_ten_digits_in_order() {
        assert!(
            DIGIT_ZEROS
                .windows(2)
                .all(|pair| pair[0].saturating_add(RUN) <= pair[1])
        );
        let digits = DIGIT_ZEROS
            .iter()
            .flat_map(|zero| (0..RUN).map(move |value| (zero.saturating_add(value), value)));
        for (code, value) in digits {
            let letter = char::from_u32(code).unwrap();
            assert!(letter.is_numeric(), "{letter:?} is a digit");
            assert_eq!(digit_value(letter), Some(value), "{letter:?}");
        }
        assert_eq!(digit_value('a'), None);
        assert_eq!(digit_value('½'), None, "a fraction is no decimal digit");
        assert_eq!(digit_value('²'), None, "nor is a superscript");
    }

    // covers: REQ-DOUBT-013
    #[test]
    fn digits_of_other_scripts_fold_to_ascii_and_can_be_written_in_one_script() {
        assert_eq!(folded("১২"), "12");
        assert_eq!(folded("١٢"), "12");
        assert_eq!(folded("१२.५"), "12.5");
        assert_eq!(written_with("12 and ১৩", '০'), "১২ and ১৩");
        assert_eq!(written_with("১২", '0'), "12");
        assert_eq!(written_with("12", 'x'), "12", "x starts no run");
    }

    // covers: REQ-DOUBT-014
    #[test]
    fn two_ways_of_writing_a_letter_fold_to_one() {
        assert_eq!(folded("\u{09A8}\u{09AF}\u{09BC}"), "\u{09A8}\u{09DF}");
        assert_eq!(folded("\u{09AC}\u{09C7}\u{09BE}"), "\u{09AC}\u{09CB}");
        assert_eq!(folded("\u{0915}\u{093C}"), "\u{0958}");
        assert_eq!(folded("\u{09A4}\u{09CD}\u{200D}"), "\u{09CE}");
        assert_eq!(folded("\u{09B0}\u{200C}"), "\u{09B0}");
        assert_ne!(folded("ডান"), folded("বাম"));
    }
}
