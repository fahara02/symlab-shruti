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
    Corpus, Digits, MAX_ALIGN_CELLS, MAX_CHARS, MAX_WORDS, Normaliser, Ratio, Score, Side, Step,
    TulaError, cer, keyterms, score, score_counts,
};

const PLAIN: Normaliser = Normaliser::new();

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
    ]
}

fn normaliser(name: &str) -> Normaliser {
    let digits = match name {
        "ascii" => Digits::Ascii,
        "bengali" => Digits::Bengali,
        _ => Digits::Keep,
    };
    if name == "exact" {
        return Normaliser::exact();
    }
    Normaliser {
        digits,
        ..Normaliser::new()
    }
}

/// The normaliser's settings as the JavaScript port takes them.
fn settings_json(normaliser: &Normaliser) -> String {
    let digits = match normaliser.digits {
        Digits::Keep => "keep",
        Digits::Ascii => "ascii",
        Digits::Bengali => "bengali",
    };
    format!(
        concat!(
            "{{ \"lowercase\": {}, \"stripPunctuation\": {}, ",
            "\"foldWhitespace\": {}, \"digits\": \"{}\" }}"
        ),
        normaliser.lowercase, normaliser.strip_punctuation, normaliser.fold_whitespace, digits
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
