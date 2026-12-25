//! Two hearings that differ in spelling only raise no question; a difference in a decisive
//! word still does. Digits of every script ("১২" and "12"), letters Unicode writes two ways, a
//! number word and its digits, and equivalents of a decisive word. Bangla has a tested list
//! here, copied into the guide. A language's `digit_zero` writes digits in one script.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    missing_docs,
    unused_results
)]
#![allow(
    clippy::wildcard_enum_match_arm,
    clippy::too_many_lines,
    clippy::cognitive_complexity
)]

#[path = "../support/mod.rs"]
mod support;

use shruti_core::*;
use support::setup::*;

const SECOND: usize = 16_000;

/// Bangla with its decisive words, the spellings that mean the same, and its number words.
fn bangla() -> LanguageDraft {
    let words = |list: &[&str]| {
        list.iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>()
    };
    let mut bangla = LanguageDraft::new("bn", &[Script::Bengali]);
    // Presence and absence, negation, sides. Digits are decisive too (`digits_are_decisive`).
    bangla.decisive = words(&["আছে", "নেই", "না", "নয়", "ডান", "বাম"]);
    // One word, two spellings: list one of them as decisive, the other follows it.
    bangla.equivalents = vec![words(&["নেই", "নাই"]), words(&["বাম", "বাঁ"])];
    // Number words compare as their digits. "নয়" (nine) is left out: it also means "not".
    let numbers = [
        ("এক", 1),
        ("দুই", 2),
        ("তিন", 3),
        ("চার", 4),
        ("পাঁচ", 5),
        ("ছয়", 6),
        ("সাত", 7),
        ("আট", 8),
        ("দশ", 10),
        ("এগারো", 11),
        ("বারো", 12),
        ("তেরো", 13),
        ("চোদ্দ", 14),
        ("পনেরো", 15),
        ("ষোলো", 16),
        ("সতেরো", 17),
        ("আঠারো", 18),
        ("উনিশ", 19),
        ("বিশ", 20),
    ];
    bangla.number_words = numbers
        .map(|(word, value)| (word.to_owned(), value))
        .to_vec();
    bangla
}

/// Settings with the Bangla list in place of the plain Bangla, and a second hearing.
fn with_bangla(draft: &mut SettingsDraft) {
    draft.live_words = false;
    draft.second_hearing = true;
    draft.languages[1] = bangla();
}

/// Part 0 heard as `first` and, the second time, as `second`, in language `code`.
fn hear_twice(
    code: &str,
    change: impl FnOnce(&mut SettingsDraft),
    first: &str,
    second: &str,
) -> Dictation {
    let (mut dictation, _) = start_with(|draft| {
        with_bangla(draft);
        change(draft);
    });
    dictation.step(
        TimeMs(1),
        &Command::Language {
            code: code.to_owned(),
        },
    );
    let steps = speak(&mut dictation, 2, 0, 0, SECOND);
    let wishes = hear_wishes(&steps);
    heard(&mut dictation, 3, wishes[0].id, first);
    heard(&mut dictation, 4, wishes[1].id, second);
    dictation
}

fn asks(code: &str, first: &str, second: &str) -> bool {
    let dictation = hear_twice(code, |_| {}, first, second);
    let phrase = phrases(&dictation).remove(0);
    let questions = !dictation.board().questions.is_empty();
    assert_eq!(phrase.doubt.disputed, questions, "{first} / {second}");
    questions
}

// covers: REQ-DOUBT-013
#[test]
fn digits_of_two_scripts_are_the_same_number() {
    assert!(!asks("en", "size 12 mm", "size ১২ mm"));
    assert!(!asks("en", "size ١٢ mm", "size 12 mm"));
    assert!(asks("en", "size ১২ mm", "size 13 mm"));
    assert!(!asks("bn", "জানালা ১২ মিমি", "জানালা 12 মিমি"));
    assert!(asks("bn", "জানালা ১২ মিমি", "জানালা ১৩ মিমি"));
}

// covers: REQ-DOUBT-013
#[test]
fn digit_zero_writes_the_digits_of_a_phrase_in_one_script() {
    let zero = |draft: &mut SettingsDraft| draft.languages[1].digit_zero = Some('০');
    let dictation = hear_twice("bn", zero, "জানালা 12 মিমি", "জানালা 13 মিমি");
    let phrase = phrases(&dictation).remove(0);
    assert_eq!(phrase.text.as_str(), "জানালা ১২ মিমি");
    let question = dictation.board().questions.values().next().unwrap();
    let options: Vec<&str> = question.options.iter().map(Spoken::as_str).collect();
    assert_eq!(options, vec!["১২", "১৩"], "the second hearing's option too");
    let unchanged = hear_twice("bn", |_| {}, "জানালা 12 মিমি", "জানালা 12 মিমি");
    assert_eq!(
        phrases(&unchanged)[0].text.as_str(),
        "জানালা 12 মিমি",
        "left out: as heard"
    );
    let mut wrong = draft();
    wrong.languages[1].digit_zero = Some('x');
    assert!(
        Settings::check(&wrong).is_err(),
        "a zero must start a run of digits"
    );
}

// covers: REQ-DOUBT-014
#[test]
fn bangla_spellings_raise_no_question_and_decisive_words_do() {
    let same = [
        ("জানালা নেই", "জানালা নাই"),
        ("বাম দিকে ফাটল", "বাঁ দিকে ফাটল"),
        ("দরজা খোলা নয়", "দরজা খোলা ন\u{09AF}\u{09BC}"),
        ("দরজা খোলা নয়", "দরজা খোলা নয়\u{200C}"),
        ("জানালা বারো মিমি", "জানালা ১২ মিমি"),
        ("জানালা বারো মিমি", "জানালা 12 মিমি"),
        ("ছয় জানালা", "ছ\u{09AF}\u{09BC} জানালা"),
    ];
    for (first, second) in same {
        assert!(!asks("bn", first, second), "{first} / {second}");
    }
    let different = [
        ("জানালা আছে", "জানালা নেই"),
        ("জানালা নাই", "জানালা আছে"),
        ("ডান জানালা", "বাম জানালা"),
        ("ডান জানালা", "বাঁ জানালা"),
        ("জানালা নাই", "জানালা"),
        ("জানালা বারো মিমি", "জানালা তেরো মিমি"),
        ("জানালা বারো মিমি", "জানালা ১৩ মিমি"),
    ];
    for (first, second) in different {
        assert!(asks("bn", first, second), "{first} / {second}");
    }
}

// covers: REQ-DOUBT-014, REQ-DOUBT-002
#[test]
fn equivalents_and_number_words_in_english() {
    let english = |draft: &mut SettingsDraft| {
        let language = &mut draft.languages[0];
        language.number_words = vec![("twelve".to_owned(), 12), ("thirteen".to_owned(), 13)];
        language.equivalents = vec![vec!["left".to_owned(), "l".to_owned()]];
    };
    let ask = |first: &str, second: &str| {
        let dictation = hear_twice("en", english, first, second);
        !dictation.board().questions.is_empty()
    };
    assert!(!ask("size twelve mm", "size 12 mm"));
    assert!(
        ask("size twelve mm", "size thirteen mm"),
        "number words are decisive"
    );
    assert!(!ask("the left door", "the L door"));
    assert!(
        ask("the l door", "the door"),
        "an equivalent of a decisive word is decisive"
    );
    let mut two = draft();
    two.languages[1] = bangla();
    two.languages[1].decisive.push("নাই".to_owned());
    assert!(
        Settings::check(&two).is_err(),
        "a group holds one listed decisive word"
    );
    let mut number = draft();
    number.languages[1] = bangla();
    number.languages[1]
        .equivalents
        .push(vec!["12".to_owned(), "বারো".to_owned()]);
    assert!(
        Settings::check(&number).is_ok(),
        "the same number twice is one meaning"
    );
}
