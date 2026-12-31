//! Reading a JSON answer by the paths of [`AnswerPaths`]: the text, the flags, and the words
//! with their times, confidences and, when a speaker path is set, speaker labels (turned into
//! speaker turns). Words are kept only when they are the text's words one by one; otherwise the
//! text stands alone. Nothing of the answer is logged.

use serde_json::Value;
use shruti_core::{Permille, Spoken, WordTime};

use super::settings::AnswerPaths;
use crate::http::answer::milliseconds;
use crate::recognise::{HearFailure, Heard, HeardTimed};
use crate::turns::{Diarized, turns_of_labels};

/// One word as the answer gives it, its pieces joined.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Word {
    text: String,
    start_ms: Option<u32>,
    end_ms: Option<u32>,
    confidence: Option<Permille>,
    speaker: Option<String>,
}

/// What an element of the words array is.
enum Piece {
    /// (A piece of) a word.
    Word,
    /// What separates words.
    Spacing,
    /// Anything else, such as a sound event: skipped.
    Other,
}

/// What a JSON answer says was heard.
///
/// # Errors
///
/// [`HearFailure::Broken`] when the answer is not JSON, or has no text and is not marked silent.
pub(crate) fn heard_of(
    body: &[u8],
    paths: &AnswerPaths,
    speaker: Option<&str>,
) -> Result<Diarized, HearFailure> {
    let value: Value = serde_json::from_slice(body).map_err(|_| HearFailure::Broken)?;
    if flag(&value, paths.silence.as_deref()) {
        return Ok(Diarized::new(silence()));
    }
    let text = at(&value, &paths.text)
        .and_then(Value::as_str)
        .ok_or(HearFailure::Broken)?
        .trim();
    if text.is_empty() {
        return Ok(Diarized::new(silence()));
    }
    let words = paths
        .words
        .as_deref()
        .and_then(|path| at(&value, path))
        .and_then(Value::as_array)
        .and_then(|elements| joined(elements, (paths, speaker)))
        .filter(|words| same_words(words, text))
        .unwrap_or_default();
    let confidence = words.iter().filter_map(|word| word.confidence).min();
    let labels: Vec<Option<(&str, Option<Permille>)>> = words
        .iter()
        .map(|word| word.speaker.as_deref().map(|label| (label, None)))
        .collect();
    let timed = HeardTimed {
        heard: Heard {
            text: Spoken::new(text.to_owned()),
            confidence,
        },
        times: times_of(&words),
        provisional: flag(&value, paths.provisional.as_deref()),
    };
    Ok(Diarized::new(timed).with_turns(turns_of_labels(&labels)))
}

/// The time of every word, or none when one of them has no time.
fn times_of(words: &[Word]) -> Vec<WordTime> {
    words
        .iter()
        .map(|word| {
            Some(WordTime {
                start_ms: word.start_ms?,
                end_ms: word.end_ms?,
            })
        })
        .collect::<Option<Vec<WordTime>>>()
        .unwrap_or_default()
}

/// Nothing heard: empty text, no times, no confidence.
fn silence() -> HeardTimed {
    HeardTimed {
        heard: Heard {
            text: Spoken::default(),
            confidence: None,
        },
        times: Vec::new(),
        provisional: false,
    }
}

/// RULE 1: the words, one by one, are the words of the text (parted by spaces).
fn same_words(words: &[Word], text: &str) -> bool {
    let mut said = text.split_whitespace();
    let all_match = words
        .iter()
        .all(|word| said.next() == Some(word.text.trim()));
    all_match && said.next().is_none()
}

/// The words of the array, pieces between spacings joined; `None` when an element that counts
/// as a word has no readable text, so that the list is dropped as a whole.
fn joined(elements: &[Value], (paths, speaker): (&AnswerPaths, Option<&str>)) -> Option<Vec<Word>> {
    let mut words = Vec::new();
    let mut open: Option<Word> = None;
    for element in elements {
        match piece_of(element, paths) {
            Piece::Word => {
                let piece = word_of(element, (paths, speaker))?;
                let word = open
                    .take()
                    .map_or(piece.clone(), |word| merged(word, piece));
                if paths.word_type_spacing.is_some() {
                    open = Some(word);
                } else {
                    words.push(word);
                }
            }
            Piece::Spacing => words.extend(open.take()),
            Piece::Other => {}
        }
    }
    words.extend(open);
    Some(words)
}

/// What an element is, by its type.
fn piece_of(element: &Value, paths: &AnswerPaths) -> Piece {
    let Some(type_path) = paths.word_type.as_deref() else {
        return Piece::Word;
    };
    let kind = at(element, type_path).and_then(Value::as_str);
    if kind == Some(paths.word_type_word.as_str()) {
        Piece::Word
    } else if kind.is_some() && kind == paths.word_type_spacing.as_deref() {
        Piece::Spacing
    } else {
        Piece::Other
    }
}

/// One word element: its text, and its times and confidence when readable.
fn word_of(element: &Value, (paths, speaker): (&AnswerPaths, Option<&str>)) -> Option<Word> {
    let text = at(element, &paths.word_text)?.as_str()?.to_owned();
    let seconds = |path: Option<&str>| {
        let number = at(element, path?)?.as_number()?.to_string();
        milliseconds(&number)
    };
    let confidence = match (&paths.word_confidence, &paths.word_logprob) {
        (Some(path), _) => number_at(element, path).and_then(confidence_of_share),
        (None, Some(path)) => number_at(element, path).and_then(confidence_of_logprob),
        (None, None) => None,
    };
    Some(Word {
        text,
        start_ms: seconds(paths.word_start.as_deref()),
        end_ms: seconds(paths.word_end.as_deref()),
        confidence,
        speaker: speaker.and_then(|path| label_at(element, path)),
    })
}

/// A speaker label at a path: a string, or a whole number written as one (`0`, `1`).
fn label_at(element: &Value, path: &str) -> Option<String> {
    match at(element, path)? {
        Value::String(label) => Some(label.clone()),
        Value::Number(number) => number.as_u64().map(|number| number.to_string()),
        Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => None,
    }
}

/// Two pieces of one word as one: the text joined, from the first's start to the second's
/// end, the lower confidence.
fn merged(first: Word, second: Word) -> Word {
    let confidence = match (first.confidence, second.confidence) {
        (Some(one), Some(other)) => Some(one.min(other)),
        (one, other) => one.or(other),
    };
    Word {
        text: format!("{}{}", first.text, second.text),
        start_ms: first.start_ms.or(second.start_ms),
        end_ms: second.end_ms.or(first.end_ms),
        confidence,
        speaker: first.speaker.or(second.speaker),
    }
}

/// The value at a dot path: each step is a key, or an index into an array.
pub(crate) fn at<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.')
        .try_fold(value, |inside, step| match inside {
            Value::Array(elements) => elements.get(step.parse::<usize>().ok()?),
            Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Object(_) => inside.get(step),
        })
}

/// A flag at a path; false when there is no path, no value or no boolean.
fn flag(value: &Value, path: Option<&str>) -> bool {
    path.and_then(|path| at(value, path))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// A number at a path, in thousandths (rounded toward zero).
fn number_at(value: &Value, path: &str) -> Option<i64> {
    thousandths(&at(value, path)?.as_number()?.to_string())
}

/// A share from 0 to 1, in thousandths, as a permille; `None` outside that range.
fn confidence_of_share(thousandths: i64) -> Option<Permille> {
    Permille::new(u16::try_from(thousandths).ok()?)
}

/// `exp(x)` for x = -n/10, n = 0 to 80, in billionths: the table the confidence of a
/// log-probability is read from, so that no floating point is needed.
const EXP_TENTHS: [i64; 81] = [
    1_000_000_000,
    904_837_418,
    818_730_753,
    740_818_221,
    670_320_046,
    606_530_660,
    548_811_636,
    496_585_304,
    449_328_964,
    406_569_660,
    367_879_441,
    332_871_084,
    301_194_212,
    272_531_793,
    246_596_964,
    223_130_160,
    201_896_518,
    182_683_524,
    165_298_888,
    149_568_619,
    135_335_283,
    122_456_428,
    110_803_158,
    100_258_844,
    90_717_953,
    82_084_999,
    74_273_578,
    67_205_513,
    60_810_063,
    55_023_220,
    49_787_068,
    45_049_202,
    40_762_204,
    36_883_167,
    33_373_270,
    30_197_383,
    27_323_722,
    24_723_526,
    22_370_772,
    20_241_911,
    18_315_639,
    16_572_675,
    14_995_577,
    13_568_559,
    12_277_340,
    11_108_997,
    10_051_836,
    9_095_277,
    8_229_747,
    7_446_583,
    6_737_947,
    6_096_747,
    5_516_564,
    4_991_594,
    4_516_581,
    4_086_771,
    3_697_864,
    3_345_965,
    3_027_555,
    2_739_445,
    2_478_752,
    2_242_868,
    2_029_431,
    1_836_305,
    1_661_557,
    1_503_439,
    1_360_368,
    1_230_912,
    1_113_775,
    1_007_785,
    911_882,
    825_105,
    746_586,
    675_539,
    611_253,
    553_084,
    500_451,
    452_827,
    409_735,
    370_744,
    335_463,
];

/// Thousandths in a tenth.
const PER_TENTH: i64 = 100;

/// Billionths in a permille.
const PER_PERMILLE: i64 = 1_000_000;

/// The confidence of a natural log-probability given in thousandths: `exp(logprob)` as a
/// permille, read from a table of tenths and drawn straight between them (off by less than
/// 0.2 % of the value, far below a permille's step). A log-probability above 0 counts as 0;
/// below -8 the confidence is 0.
fn confidence_of_logprob(thousandths: i64) -> Option<Permille> {
    let below = thousandths.min(0).checked_neg()?;
    let tenth = usize::try_from(below.checked_div(PER_TENTH)?).ok()?;
    let rest = below.checked_rem(PER_TENTH)?;
    let (Some(high), Some(low)) = (
        EXP_TENTHS.get(tenth),
        EXP_TENTHS.get(tenth.saturating_add(1)),
    ) else {
        return Permille::new(0);
    };
    let drop = high
        .checked_sub(*low)?
        .checked_mul(rest)?
        .checked_div(PER_TENTH)?;
    let billionths = high.checked_sub(drop)?;
    let rounded = billionths
        .checked_add(PER_PERMILLE / 2)?
        .checked_div(PER_PERMILLE)?;
    Permille::new(u16::try_from(rounded).ok()?)
}

/// Thousandths in a number written in decimal, such as `-0.125` or `5e-2`, rounded toward zero;
/// `None` when it is not such a number or too large.
fn thousandths(number: &str) -> Option<i64> {
    match number.strip_prefix('-') {
        Some(magnitude) => unsigned_thousandths(magnitude)?.checked_neg(),
        None => unsigned_thousandths(number),
    }
}

/// Thousandths in a number without a sign, rounded down.
fn unsigned_thousandths(number: &str) -> Option<i64> {
    let (mantissa, exponent) = match number.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().ok()?),
        None => (number, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    if whole.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let shift = exponent
        .checked_add(3)?
        .checked_sub(i32::try_from(fraction.len()).ok()?)?;
    if shift >= 0 {
        let scale = 10_i64.checked_pow(shift.unsigned_abs())?;
        return digits.parse::<i64>().ok()?.checked_mul(scale);
    }
    let dropped = usize::try_from(shift.unsigned_abs()).ok()?;
    let kept = digits.len().saturating_sub(dropped);
    match digits.get(..kept) {
        Some("") | None => Some(0),
        Some(kept) => kept.parse::<i64>().ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_become_thousandths() {
        let cases = [
            ("0", Some(0)),
            ("1", Some(1_000)),
            ("0.875", Some(875)),
            ("-0.1053", Some(-105)),
            ("5e-2", Some(50)),
            ("-1.5E1", Some(-15_000)),
            (".5", None),
            ("x", None),
        ];
        for (number, wanted) in cases {
            assert_eq!(thousandths(number), wanted, "{number}");
        }
    }

    // covers: REQ-HTTPJSON-002
    #[test]
    fn a_log_probability_becomes_its_confidence() {
        let permille = |thousandths| confidence_of_logprob(thousandths).map(Permille::get);
        assert_eq!(permille(0), Some(1_000));
        assert_eq!(permille(250), Some(1_000), "above 0 counts as 0");
        let near = |thousandths, wanted: u16| {
            let found = permille(thousandths).unwrap();
            assert!(
                found.abs_diff(wanted) <= 1,
                "{thousandths}: {found} for {wanted}"
            );
        };
        near(-105, 900);
        near(-693, 500);
        near(-2_303, 100);
        near(-1_000, 368);
        assert_eq!(permille(-7_000), Some(1));
        assert_eq!(permille(-9_000), Some(0));
        assert_eq!(permille(i64::MIN), None);
    }

    #[test]
    fn dot_paths_step_into_objects_and_arrays() {
        let value: Value =
            serde_json::from_str(r#"{"result":{"alternatives":[{"text":"no"}]}}"#).unwrap();
        let found = at(&value, "result.alternatives.0.text").and_then(Value::as_str);
        assert_eq!(found, Some("no"));
        assert!(at(&value, "result.alternatives.1.text").is_none());
        assert!(at(&value, "result.missing").is_none());
    }
}
