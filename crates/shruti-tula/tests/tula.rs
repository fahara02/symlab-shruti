//! The scorer: normalising, the word and character error rates, the alignment and its
//! tie-breaking, key terms, the limits, corpus sums, and the vectors the JavaScript port is
//! checked against.
#![allow(
    clippy::unwrap_used,
    clippy::as_conversions,
    clippy::float_arithmetic,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    missing_docs,
    unused_results
)]

use shruti_tula::{
    Corpus, Digits, MAX_ALIGN_CELLS, MAX_CHARS, MAX_NUMBER_WORDS, MAX_WORDS, Normalisation,
    Normaliser, Numbers, Ratio, Score, Side, Step, TulaError, cer, keyterms, score, score_counts,
};

const PLAIN: Normaliser = Normaliser::new();
const NUMBERS: Normalisation = Normaliser::new().numbers(Numbers::Digits);

/// Each text as [`NUMBERS`] gives it, against the expected.
fn rewritten(pairs: &[(&str, &str)]) {
    for (text, expected) in pairs {
        assert_eq!(NUMBERS.normalise(text), *expected, "{text}");
    }
}

fn wer(reference: &str, hypothesis: &str) -> Score {
    score(reference, hypothesis, &PLAIN).unwrap()
}

fn counts(score: &Score) -> (usize, usize, usize) {
    (score.substitutions, score.deletions, score.insertions)
}

fn same(word: &str) -> Step {
    Step::Same(word.to_owned())
}

fn sub(reference: &str, hypothesis: &str) -> Step {
    Step::Substitute {
        reference: reference.to_owned(),
        hypothesis: hypothesis.to_owned(),
    }
}

// covers: REQ-TULA-001
#[test]
fn the_normaliser_folds_case_punctuation_whitespace_digits_and_bengali_spellings() {
    assert_eq!(PLAIN.normalise("  Hello,\tWORLD!  "), "hello world");
    assert_eq!(
        PLAIN.normalise("Don't stop — well-known"),
        "dont stop well known"
    );
    assert_eq!(PLAIN.normalise("আকাশ পরিষ্কার। বৃষ্টি॥"), "আকাশ পরিষ্কার বৃষ্টি");
    assert_eq!(PLAIN.normalise("a\u{200C}b\u{FEFF}"), "ab");
    let ascii = Normaliser {
        digits: Digits::Ascii,
        ..Normaliser::new()
    };
    assert_eq!(ascii.normalise("৫ টা ১০"), "5 টা 10");
    let bengali = Normaliser {
        digits: Digits::Bengali,
        ..Normaliser::new()
    };
    assert_eq!(bengali.normalise("5 টা 10"), "৫ টা ১০");
    // The precomposed and the decomposed spellings are one.
    assert_eq!(
        PLAIN.normalise("\u{09AF}\u{09BE}\u{09DF}"),
        PLAIN.normalise("\u{09AF}\u{09BE}\u{09AF}\u{09BC}")
    );
    assert_eq!(
        PLAIN.normalise("\u{0995}\u{09C7}\u{09BE}"),
        "\u{0995}\u{09CB}"
    );
    assert_eq!(
        PLAIN.normalise("\u{0995}\u{09C7}\u{09D7}"),
        "\u{0995}\u{09CC}"
    );
    let exact = Normaliser::exact();
    assert_eq!(exact.normalise(" A,  b "), " A,  b ");
    assert_eq!(exact.words(" A,  b "), vec!["A,", "b"]);
}

// covers: REQ-TULA-002
#[test]
fn known_word_error_rates_and_the_empty_texts() {
    let score = wer("the cat sat on the mat", "The cat sit on mat.");
    assert_eq!(counts(&score), (1, 1, 0));
    assert_eq!((score.words_ref, score.words_hyp), (6, 5));
    assert_eq!(score.wer(), Ratio { part: 2, whole: 6 });
    assert_eq!(score.wer().permille(), Some(333));
    assert_eq!(
        score.alignment,
        vec![
            same("the"),
            same("cat"),
            sub("sat", "sit"),
            same("on"),
            Step::Delete("the".to_owned()),
            same("mat"),
        ]
    );
    assert_eq!(
        wer("Hello, World!", "hello world").wer().permille(),
        Some(0)
    );

    let empty = wer("", "  ");
    assert_eq!(
        (counts(&empty), empty.wer().permille()),
        ((0, 0, 0), Some(0))
    );
    assert!(empty.alignment.is_empty());
    assert!((empty.wer().as_f64() - 0.0).abs() < f64::EPSILON);

    let nothing_said = wer("", "hello there");
    assert_eq!(counts(&nothing_said), (0, 0, 2));
    assert_eq!(nothing_said.wer().permille(), None);
    assert!(nothing_said.wer().as_f64().is_infinite());

    let nothing_heard = wer("a b c", "");
    assert_eq!(counts(&nothing_heard), (0, 3, 0));
    assert_eq!(nothing_heard.wer().permille(), Some(1_000));

    let doubled = wer("go", "go go go");
    assert_eq!(doubled.wer().permille(), Some(2_000));
    assert!((doubled.wer().as_f64() - 2.0).abs() < f64::EPSILON);

    // Rounding is half up, once.
    assert_eq!(Ratio { part: 2, whole: 3 }.permille(), Some(667));
    assert_eq!(Ratio { part: 1, whole: 16 }.permille(), Some(63));
    assert_eq!(Ratio { part: 1, whole: 8 }.permille(), Some(125));
}

/// Words from a small vocabulary, so pairs share words and ties abound.
fn words(seed: u32, count: usize) -> String {
    let vocabulary = ["rain", "sun", "wind", "cloud", "snow"];
    let mut state = seed;
    let mut out = Vec::new();
    for _ in 0..count {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        out.push(vocabulary[(state >> 24) as usize % vocabulary.len()]);
    }
    out.join(" ")
}

// covers: REQ-TULA-003
#[test]
fn ties_prefer_the_diagonal_and_the_alignment_never_changes() {
    // Two substitutions and a deletion with an insertion cost the same: substitutions win.
    assert_eq!(
        wer("a b", "b a").alignment,
        vec![sub("a", "b"), sub("b", "a")]
    );
    assert_eq!(
        wer("a", "b c").alignment,
        vec![Step::Insert("b".to_owned()), sub("a", "c")]
    );
    assert_eq!(
        wer("a b", "c").alignment,
        vec![Step::Delete("a".to_owned()), sub("b", "c")]
    );
    for seed in 0..60_u32 {
        let reference = words(seed, (seed % 13) as usize);
        let hypothesis = words(seed.wrapping_mul(7).wrapping_add(3), (seed % 17) as usize);
        let first = wer(&reference, &hypothesis);
        assert_eq!(first, wer(&reference, &hypothesis));
        // The counts alone (swept along the shorter text) are the alignment's counts.
        let alone = score_counts(&reference, &hypothesis, &PLAIN).unwrap();
        assert_eq!(counts(&alone), counts(&first), "{reference} | {hypothesis}");
        assert!(alone.alignment.is_empty());
        let steps = |kind: fn(&Step) -> bool| first.alignment.iter().filter(|s| kind(s)).count();
        assert_eq!(
            steps(|s| matches!(s, Step::Substitute { .. })),
            first.substitutions
        );
        assert_eq!(steps(|s| matches!(s, Step::Delete(_))), first.deletions);
        assert_eq!(steps(|s| matches!(s, Step::Insert(_))), first.insertions);
        let refs = first.alignment.len() - first.insertions;
        assert_eq!(refs, first.words_ref);
    }
}

// covers: REQ-TULA-004
#[test]
fn bengali_text_with_danda_and_bengali_digits() {
    let said = "আজ আকাশ পরিষ্কার। কাল বৃষ্টি হবে॥";
    assert_eq!(
        wer(said, "আজ আকাশ পরিষ্কার কাল বৃষ্টি হবে").wer().permille(),
        Some(0)
    );
    let kept = wer("ট্রেন ৫ টায় ছাড়বে", "ট্রেন 5 টায় ছাড়বে");
    assert_eq!(
        (counts(&kept), kept.wer().permille()),
        ((1, 0, 0), Some(250))
    );
    let ascii = Normaliser {
        digits: Digits::Ascii,
        ..Normaliser::new()
    };
    let mapped = score("ট্রেন ৫ টায় ছাড়বে", "ট্রেন 5 টায় ছাড়বে", &ascii).unwrap();
    assert_eq!(mapped.wer().permille(), Some(0));
    // A vowel sign is a character of its own.
    let signs = cer("কি", "কী", &PLAIN).unwrap();
    assert_eq!((signs.chars_ref, signs.substitutions), (2, 1));
    assert_eq!(signs.cer().permille(), Some(500));
    let spelled = cer("যায়", "\u{09AF}\u{09BE}\u{09AF}\u{09BC}", &PLAIN).unwrap();
    assert_eq!(spelled.errors(), 0);
}

// covers: REQ-TULA-005
#[test]
fn mixed_script_and_the_character_error_rate() {
    let mixed = wer("আমি Airport যাব", "আমি airport যাবো");
    assert_eq!(
        mixed.alignment,
        vec![same("আমি"), same("airport"), sub("যাব", "যাবো")]
    );
    assert_eq!(mixed.wer().permille(), Some(333));
    let letters = cer("abc", "abd", &PLAIN).unwrap();
    assert_eq!(
        (letters.substitutions, letters.cer().permille()),
        (1, Some(333))
    );
    // Spaces are characters.
    let joined = cer("a b", "ab", &PLAIN).unwrap();
    assert_eq!((joined.chars_ref, joined.deletions), (3, 1));
    let empty = cer("", "", &PLAIN).unwrap();
    assert_eq!(empty.cer().permille(), Some(0));
}

// covers: REQ-TULA-006
#[test]
fn key_terms_are_word_sequences_counted_apart() {
    let terms: Vec<String> = [
        "New York",
        "Grand Central",
        "york",
        "",
        "grand  central!",
        "york new",
    ]
    .iter()
    .map(|term| (*term).to_owned())
    .collect();
    let said = "The train to New York leaves from Grand Central.";
    let heard = "the train to new work leaves from grand central station, grand central";
    let score = keyterms(said, heard, &terms, &PLAIN).unwrap();
    assert_eq!((score.expected, score.found, score.false_alarms), (3, 1, 1));
    assert_eq!(score.missed, vec!["New York".to_owned(), "york".to_owned()]);
    assert_eq!(score.terms.len(), 4);
    assert_eq!(score.terms[1].hypothesis, 2);
    assert_eq!(score.terms[3].reference, 0);
    assert_eq!(score.miss_rate().permille(), Some(667));
    let none = keyterms(said, heard, &[], &PLAIN).unwrap();
    assert_eq!(none.miss_rate().permille(), Some(0));
    let bangla = vec!["ঢাকা বিমানবন্দর".to_owned()];
    let found = keyterms("ঢাকা বিমানবন্দর যাব।", "ঢাকা বিমানবন্দর যাবো", &bangla, &PLAIN).unwrap();
    assert_eq!((found.expected, found.found), (1, 1));
}

// covers: REQ-TULA-007
#[test]
fn texts_past_the_limits_are_refused() {
    let long = vec!["wind"; MAX_WORDS + 1].join(" ");
    let refused = Err(TulaError::TooLong {
        side: Side::Reference,
        units: MAX_WORDS + 1,
        max: MAX_WORDS,
    });
    assert_eq!(score(&long, "wind", &PLAIN), refused);
    assert_eq!(score_counts(&long, "wind", &PLAIN), refused);
    assert!(keyterms(&long, "wind", &[], &PLAIN).is_err());
    assert_eq!(
        score_counts("wind", &long, &PLAIN),
        Err(TulaError::TooLong {
            side: Side::Hypothesis,
            units: MAX_WORDS + 1,
            max: MAX_WORDS,
        })
    );
    let chars = "a".repeat(MAX_CHARS + 1);
    assert!(matches!(
        cer(&chars, "a", &PLAIN),
        Err(TulaError::TooLong {
            side: Side::Reference,
            ..
        })
    ));
    // Too long to align, but not to count.
    let side = 4_200;
    assert!((side + 1) * (side + 1) > MAX_ALIGN_CELLS);
    let reference = words(1, side);
    let hypothesis = words(2, side);
    assert!(matches!(
        score(&reference, &hypothesis, &PLAIN),
        Err(TulaError::TooLongToAlign { .. })
    ));
    let counted = score_counts(&reference, &hypothesis, &PLAIN).unwrap();
    assert_eq!(counted.words_ref, side);
    assert!(counted.errors() > 0 && counted.errors() <= side);
}

// covers: REQ-TULA-008
#[test]
fn a_corpus_sums_every_word_and_keeps_the_worst() {
    let mut corpus = Corpus::new(2);
    corpus.add(
        "long",
        &wer(
            "one two three four five six seven eight nine ten",
            "one two",
        ),
    );
    corpus.add("short", &wer("rain today", "train to day"));
    corpus.add("tie", &wer("rain today", "train to day"));
    corpus.add("quiet", &wer("", "hum"));
    let totals = corpus.totals();
    assert_eq!(totals.utterances, 4);
    assert_eq!(totals.words_ref, 14);
    // 8 deletions, 2 × (2 substitutions + 1 insertion), 1 insertion: 15 over 14 words.
    assert_eq!(
        totals.wer(),
        Ratio {
            part: 15,
            whole: 14
        }
    );
    assert_eq!(totals.wer().permille(), Some(1_071));
    let worst: Vec<&str> = corpus.worst().iter().map(|w| w.id.as_str()).collect();
    assert_eq!(worst, vec!["quiet", "short"]);
    corpus.add_chars(&cer("abc", "abd", &PLAIN).unwrap());
    corpus.add_chars(&cer("ab", "ab", &PLAIN).unwrap());
    assert_eq!(corpus.totals().cer(), Ratio { part: 1, whole: 5 });
    let terms = vec!["rain".to_owned()];
    corpus.add_keyterms(&keyterms("rain today", "train to day", &terms, &PLAIN).unwrap());
    corpus.add_keyterms(&keyterms("rain rain", "rain", &terms, &PLAIN).unwrap());
    assert_eq!(
        corpus.totals().keyterm_miss_rate(),
        Ratio { part: 2, whole: 3 }
    );
    assert!(Corpus::new(0).worst().is_empty());
}

// covers: REQ-TULA-010
#[test]
fn english_number_words_become_canonical_digits() {
    rewritten(&[
        ("twenty-five", "25"),
        ("twenty five people", "25 people"),
        ("Twenty-Five", "25"),
        ("zero", "0"),
        ("nineteen", "19"),
        ("ninety nine", "99"),
        ("two hundred and five", "205"),
        ("two hundred five", "205"),
        ("three thousand four hundred", "3400"),
        ("a hundred", "100"),
        ("a thousand and one", "1001"),
        (
            "one hundred twenty three thousand four hundred fifty six",
            "123456",
        ),
        ("two million five hundred thousand", "2500000"),
        ("three billion and seven", "3000000007"),
        ("twelve hundred", "1200"),
        ("one point five", "1.5"),
        ("zero point five", "0.5"),
        ("two point five zero", "2.5"),
        ("one point five million", "1500000"),
        ("25 thousand", "25000"),
        ("1.5 million", "1500000"),
        ("two thousand 500", "2500"),
        ("two lakh", "200000"),
        ("one two three", "1 2 3"),
        ("nineteen ninety", "19 90"),
        ("five and six", "5 and 6"),
        // Punctuation goes first, so numbers apart only by a comma may join.
        ("one hundred, five", "105"),
        ("hundred thousand a", "hundred thousand a"),
        ("a point", "a point"),
        ("one point", "1 point"),
        ("twelve hundred thousand", "1200 thousand"),
        ("five thousand million", "5000 million"),
        // Ordinals stay; "second" is a unit of time as well.
        ("twenty first", "twenty first"),
        ("the fifth train", "the fifth train"),
        ("twenty second", "20 second"),
        // Both texts are rewritten alike, pronouns too.
        ("the one", "the 1"),
        ("at one point five", "at 1.5"),
    ]);
    // With punctuation kept, a hyphenated word is a number only as one whole.
    let exact = Normaliser::exact().numbers(Numbers::Digits);
    assert_eq!(exact.normalise("twenty-five five-twenty"), "25 five-twenty");
    assert_eq!(exact.normalise("five,"), "five,");
    assert_eq!(
        exact.normalise(" twenty  five \tseats"),
        " 25 \tseats",
        "the space between the words of a number goes, every other stays"
    );
}

// covers: REQ-TULA-011
#[test]
fn bengali_number_words_become_canonical_digits() {
    rewritten(&[
        ("শূন্য", "0"),
        ("শুন্য", "0"),
        ("এক দুই তিন", "1 2 3"),
        ("দু", "2"),
        ("পঁচিশ পচিশ", "25 25"),
        ("উনআশি ঊনআশি উনাশি", "79 79 79"),
        ("নিরানব্বই", "99"),
        ("কুড়ি", "20"),
        ("একশ", "100"),
        ("একশো একশত", "100 100"),
        ("দুশো ছশো নশো", "200 600 900"),
        ("একশো এক", "101"),
        ("পাঁচ শ", "500"),
        ("পাঁচশ পাঁচ", "505"),
        ("দুই হাজার পাঁচশ", "2500"),
        ("পনেরো লাখ", "1500000"),
        ("দুই লক্ষ পঞ্চাশ হাজার", "250000"),
        ("তিন কোটি", "30000000"),
        ("একশো বিশ কোটি", "1200000000"),
        ("সাড়ে তিন", "3.5"),
        ("সাড়ে তিন হাজার", "3500"),
        ("সাড়ে তিনশ", "350"),
        ("দেড়", "1.5"),
        ("দেড়শ", "150"),
        ("দেড় হাজার", "1500"),
        ("আড়াই", "2.5"),
        ("আড়াইশো", "250"),
        ("আড়াই লাখ", "250000"),
        ("তিন দশমিক পাঁচ", "3.5"),
        ("তিন দশমিক পঁচিশ", "3.25"),
        ("শূন্য দশমিক পাঁচ শূন্য", "0.5"),
        ("সাড়ে তিন হাজার দুইশ", "3500 200"),
        ("হাজার শ লাখ", "হাজার শ লাখ"),
        ("লক্ষ করুন", "লক্ষ করুন"),
        // Classifiers and ordinals are not cardinals; they stay.
        ("দুটো পাঁচটা প্রথম", "দুটো পাঁচটা প্রথম"),
        ("এটা ভালো নয়", "এটা ভালো 9"),
        ("৫ টা ১০", "5 টা 10"),
    ]);
    // The other spelling of য় and ড় is one.
    assert_eq!(NUMBERS.normalise("ছ\u{09DF} সা\u{09DC}ে তিন"), "6 3.5");
}

// covers: REQ-TULA-012
#[test]
fn digit_literals_units_mixed_scripts_and_the_bounds() {
    rewritten(&[
        ("1,500", "1500"),
        ("1,500,000 and 15,00,000", "1500000 and 1500000"),
        ("১,৫০,০০০", "150000"),
        ("2,500.75", "2500.75"),
        ("007 2.50 2.0 0.50 00.5", "7 2.5 2 0.5 0.5"),
        ("1.2.3 1,2 1,5000", "1 2 3 1 2 1 5000"),
        ("it is 5. then", "it is 5 then"),
        ("500mg 500 mg 1.5kg", "500mg 500 mg 1.5kg"),
        ("পাঁচশ কিলোমিটার", "500 কিলোমিটার"),
        ("আমি twenty-five মিনিট পরে", "আমি 25 মিনিট পরে"),
        ("five hundred টাকা, পাঁচশ dollars", "500 টাকা 500 dollars"),
    ]);
    // Off unless asked: the normaliser and its defaults are as they were.
    assert_eq!(Normalisation::default().numbers, Numbers::Keep);
    assert_eq!(Normalisation::default().normaliser, Normaliser::new());
    assert_eq!(
        Normalisation::from(PLAIN).normalise("twenty-five 1,500"),
        PLAIN.normalise("twenty-five 1,500")
    );
    assert_eq!(PLAIN.normalise("twenty-five 1,500"), "twenty five 1 500");
    // Numbers::Digits makes Bengali digits ASCII whatever the digits setting.
    let bengali = Normaliser {
        digits: Digits::Bengali,
        ..Normaliser::new()
    }
    .numbers(Numbers::Digits);
    assert_eq!(bengali.normalise("৫ and 5 and পাঁচ"), "5 and 5 and 5");
    // Bounds: a value past 10^20, a literal past 24 characters, or more than 12 digits after
    // the point is left as written; an expression takes at most MAX_NUMBER_WORDS words.
    rewritten(&[
        (
            "999999999999999999999 thousand",
            "999999999999999999999 thousand",
        ),
        (
            "99999999999999999999 thousand",
            "99999999999999999999 thousand",
        ),
        (
            "one point one two three four five six seven eight nine one two three four",
            "1 point 1 2 3 4 5 6 7 8 9 1 2 3 4",
        ),
        (
            "one point one two three four five six seven eight nine one two three",
            "1.123456789123",
        ),
    ]);
    let long = format!("zero point{}", " five".repeat(MAX_NUMBER_WORDS));
    assert_eq!(
        NUMBERS.normalise(&long),
        format!("0 point{}", " 5".repeat(MAX_NUMBER_WORDS)),
        "more than 12 places are left as words"
    );
    let ten = "zero point one two three four five six seven eight nine zero";
    assert_eq!(NUMBERS.normalise(ten), "0.123456789");
}

// covers: REQ-TULA-013
#[test]
fn numbers_in_words_and_digits_score_alike_only_when_asked() {
    let reference = "the train has twenty-five cars and two hundred and five seats";
    let hypothesis = "The train has 25 cars and 205 seats.";
    let kept = score(reference, hypothesis, &PLAIN).unwrap();
    assert!(kept.wer().permille().unwrap() > 0);
    let digits = score(reference, hypothesis, &NUMBERS).unwrap();
    assert_eq!(digits.wer().permille(), Some(0));
    assert_eq!(counts(&digits), (0, 0, 0));
    assert_eq!(
        cer(reference, hypothesis, &NUMBERS)
            .unwrap()
            .cer()
            .permille(),
        Some(0)
    );
    // And the reverse: digits in the reference, words heard.
    let reverse = score("ট্রেন ২,৫০০ কিমি", "ট্রেন দুই হাজার পাঁচশ কিমি", &NUMBERS).unwrap();
    assert_eq!(reverse.wer().permille(), Some(0));
    let terms = vec!["twenty five cars".to_owned()];
    let found = keyterms(reference, hypothesis, &terms, &NUMBERS).unwrap();
    assert_eq!((found.expected, found.found), (1, 1));
    let missed = keyterms(reference, hypothesis, &terms, &PLAIN).unwrap();
    assert_eq!((missed.expected, missed.found), (1, 0));
}

/// The vector cases: name, reference, hypothesis, normaliser, key terms.
fn cases() -> Vec<(
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Vec<&'static str>,
)> {
    vec![
        (
            "plain",
            "the cat sat on the mat",
            "The cat sit on mat.",
            "default",
            vec!["cat"],
        ),
        ("empty", "", "", "default", vec![]),
        ("nothing said", "", "hello there", "default", vec!["hello"]),
        ("nothing heard", "a b c", "", "default", vec!["b"]),
        ("ties", "a b", "b a", "default", vec![]),
        ("insert first", "a", "b c", "default", vec![]),
        ("doubled", "go", "go go go", "default", vec!["go"]),
        (
            "danda",
            "আজ আকাশ পরিষ্কার। কাল বৃষ্টি হবে॥",
            "আজ আকাশ পরিষ্কার কাল বৃষ্টি হবে",
            "default",
            vec!["বৃষ্টি"],
        ),
        (
            "digits kept",
            "ট্রেন ৫ টায় ছাড়বে",
            "ট্রেন 5 টায় ছাড়বে",
            "default",
            vec!["৫ টায়"],
        ),
        (
            "digits ascii",
            "ট্রেন ৫ টায় ছাড়বে",
            "ট্রেন 5 টায় ছাড়বে",
            "ascii",
            vec!["5 টায়"],
        ),
        (
            "digits bengali",
            "bus at 7 or ৮",
            "bus at ৭ or 8",
            "bengali",
            vec!["at 7"],
        ),
        (
            "spellings",
            "যায় কোথায়",
            "\u{09AF}\u{09BE}\u{09AF}\u{09BC} \u{0995}\u{09C7}\u{09BE}থায়",
            "default",
            vec![],
        ),
        ("vowel sign", "কি", "কী", "default", vec![]),
        (
            "mixed",
            "আমি Airport যাব",
            "আমি airport যাবো",
            "default",
            vec!["airport"],
        ),
        (
            "keyterms",
            "The train to New York leaves from Grand Central.",
            "the train to new work leaves from grand central station, grand central",
            "default",
            vec!["New York", "Grand Central", "york", "", "grand  central!"],
        ),
        (
            "whitespace",
            "wind\u{00A0}and\u{0085}rain\u{2003}today",
            "wind\tand\nrain  to\u{200B}day",
            "default",
            vec![],
        ),
        (
            "exact",
            " Rain, today ",
            "rain today",
            "exact",
            vec!["Rain,"],
        ),
        (
            "apostrophes",
            "it’s the machine's fault",
            "its the machines fault",
            "default",
            vec![],
        ),
        (
            "marks",
            "«snow» ¿today? 50% & more…",
            "snow today 50 more",
            "default",
            vec![],
        ),
        ("cases", "ΟΔΟΣ İstanbul", "οδοσ i̇stanbul", "default", vec![]),
        (
            "numbers kept",
            "the train has twenty-five cars and two hundred and five seats",
            "The train has 25 cars and 205 seats.",
            "default",
            vec!["twenty five cars"],
        ),
        (
            "numbers english",
            "the train has twenty-five cars and two hundred and five seats",
            "The train has 25 cars and 205 seats.",
            "numbers",
            vec!["twenty five cars", "205 seats"],
        ),
        (
            "numbers bengali",
            "ট্রেনে দুই হাজার পাঁচশ যাত্রী আর সাড়ে তিন টন মাল",
            "ট্রেনে ২,৫০০ যাত্রী আর 3.5 টন মাল",
            "numbers",
            vec!["২৫০০ যাত্রী"],
        ),
        (
            "numbers decimals",
            "wind at one point five metres, zero point five later, 2.0 tonight",
            "wind at 1.50 metres 0.5 later two tonight",
            "numbers",
            vec![],
        ),
        (
            "numbers groupings",
            "১৫,০০,০০০ টাকা and 1,500 km",
            "পনেরো লাখ টাকা and one thousand five hundred km",
            "numbers",
            vec!["1500 km"],
        ),
        (
            "numbers units",
            "পাঁচশ কিলোমিটার, 500km and 500 km",
            "৫০০ কিলোমিটার 500km and five hundred km",
            "numbers",
            vec![],
        ),
        (
            "numbers halves",
            "দেড়শ গাড়ি আড়াই হাজার লোক সাড়ে তিনশ বাস সাড়ে তিন হাজার টন",
            "150 গাড়ি 2500 লোক 350 বাস ৩৫০০ টন",
            "numbers",
            vec![],
        ),
        (
            "numbers mixed",
            "আমি twenty-five মিনিট পরে আসব, তিন দশমিক পঁচিশ km দূরে",
            "আমি 25 মিনিট পরে আসব 3.25 km দূরে",
            "numbers",
            vec!["25 মিনিট"],
        ),
        (
            "numbers words apart",
            "the twenty first train, one two three, a hundred and the one",
            "the 21st train 1 2 3 100 and the one",
            "numbers",
            vec![],
        ),
        (
            "numbers scales",
            "two million five hundred thousand, twelve hundred and 1.5 million",
            "2,500,000 1200 and one point five million",
            "numbers",
            vec![],
        ),
        (
            "numbers large bengali",
            "একশো বিশ কোটি আর দুই হাজার কোটি, নিরানব্বই, শূন্য দশমিক পাঁচ",
            "120,00,00,000 আর 2000 কোটি 99 0.50",
            "numbers",
            vec![],
        ),
        (
            "numbers exact",
            "Twenty-Five, five-twenty 1,500.",
            "25, five-twenty 1500.",
            "numbers exact",
            vec![],
        ),
    ]
}

fn normaliser(name: &str) -> Normalisation {
    let digits = match name {
        "ascii" => Digits::Ascii,
        "bengali" => Digits::Bengali,
        _ => Digits::Keep,
    };
    match name {
        "exact" => Normaliser::exact().into(),
        "numbers" => Normaliser::new().numbers(Numbers::Digits),
        "numbers exact" => Normaliser::exact().numbers(Numbers::Digits),
        _ => Normaliser {
            digits,
            ..Normaliser::new()
        }
        .into(),
    }
}

/// The normaliser's settings as the JavaScript port takes them.
fn settings_json(normalisation: &Normalisation) -> String {
    let normaliser = &normalisation.normaliser;
    let numbers = match normalisation.numbers {
        Numbers::Keep => "keep",
        Numbers::Digits => "digits",
    };
    let digits = match normaliser.digits {
        Digits::Keep => "keep",
        Digits::Ascii => "ascii",
        Digits::Bengali => "bengali",
    };
    format!(
        concat!(
            "{{ \"lowercase\": {}, \"stripPunctuation\": {}, ",
            "\"foldWhitespace\": {}, \"digits\": \"{}\", \"numbers\": \"{}\" }}"
        ),
        normaliser.lowercase,
        normaliser.strip_punctuation,
        normaliser.fold_whitespace,
        digits,
        numbers
    )
}

/// A JSON string.
fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() || matches!(c, '\u{200B}'..='\u{200D}' | '\u{FEFF}') => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn list(items: &[String]) -> String {
    format!("[{}]", items.join(", "))
}

fn permille(ratio: Ratio) -> String {
    ratio
        .permille()
        .map_or("null".to_owned(), |value| value.to_string())
}

fn step(step: &Step) -> String {
    match step {
        Step::Same(word) => list(&[quote("="), quote(word)]),
        Step::Substitute {
            reference,
            hypothesis,
        } => list(&[quote("~"), quote(reference), quote(hypothesis)]),
        Step::Delete(word) => list(&[quote("-"), quote(word)]),
        Step::Insert(word) => list(&[quote("+"), quote(word)]),
    }
}

/// One case's line of the vectors.
fn case(case: &(&str, &str, &str, &str, Vec<&str>)) -> String {
    let (name, reference, hypothesis, settings, terms) = case;
    let normaliser = normaliser(settings);
    let words = score(reference, hypothesis, &normaliser).unwrap();
    let chars = cer(reference, hypothesis, &normaliser).unwrap();
    let owned: Vec<String> = terms.iter().map(|term| (*term).to_owned()).collect();
    let found = keyterms(reference, hypothesis, &owned, &normaliser).unwrap();
    let quoted = |items: &[String]| list(&items.iter().map(|i| quote(i)).collect::<Vec<_>>());
    let number = |values: &[usize]| list(&values.iter().map(usize::to_string).collect::<Vec<_>>());
    let steps: Vec<String> = words.alignment.iter().map(step).collect();
    format!(
        concat!(
            "    {{\n      \"name\": {}, \"normaliser\": {},\n",
            "      \"reference\": {}, \"hypothesis\": {},\n",
            "      \"terms\": {},\n      \"normalised\": [{}, {}],\n",
            "      \"wer\": {}, \"werPermille\": {},\n      \"cer\": {}, \"cerPermille\": {},\n",
            "      \"alignment\": {},\n      \"keyterms\": {{ \"expected\": {}, \"found\": {}, ",
            "\"missed\": {}, \"falseAlarms\": {} }}\n    }}"
        ),
        quote(name),
        settings_json(&normaliser),
        quote(reference),
        quote(hypothesis),
        quoted(&owned),
        quote(&normaliser.normalise(reference)),
        quote(&normaliser.normalise(hypothesis)),
        number(&[
            words.substitutions,
            words.deletions,
            words.insertions,
            words.words_ref,
            words.words_hyp
        ]),
        permille(words.wer()),
        number(&[
            chars.substitutions,
            chars.deletions,
            chars.insertions,
            chars.chars_ref,
            chars.chars_hyp
        ]),
        permille(chars.cer()),
        list(&steps),
        found.expected,
        found.found,
        quoted(&found.missed),
        found.false_alarms,
    )
}

/// Writes or checks `tests/vectors.json`. With SHRUTI_TULA_WRITE=1 it writes them.
// covers: REQ-TULA-009
#[test]
fn the_vectors_file_matches() {
    let lines: Vec<String> = cases().iter().map(case).collect();
    let text = format!("{{\n  \"cases\": [\n{}\n  ]\n}}\n", lines.join(",\n"));
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors.json");
    if std::env::var("SHRUTI_TULA_WRITE").is_ok_and(|value| value == "1") {
        let written = std::fs::write(path, &text);
        assert!(written.is_ok(), "write the vectors");
    }
    let kept = std::fs::read_to_string(path).unwrap_or_default();
    assert_eq!(
        kept, text,
        "tests/vectors.json is out of date: run with SHRUTI_TULA_WRITE=1"
    );
}
