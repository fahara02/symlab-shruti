//! A spoken heading misheard. A phrase said on its own that is close to the spoken name of a
//! field in its language, but not equal to it ("Sommery." for "Summary"), is put to the person
//! as a question, never guessed: written as it is, it would be text, and every phrase after it
//! would go to the field before. A second hearing that wrote the name exactly settles it.
//!
//! Closeness is counted in edits of letters (insert, delete, replace) per thousand letters of
//! the longer of the phrase and the name, both in normal form; marks that combine with a letter
//! count as letters. The limit is the language's `near_heading_permille`. A phrase holding a
//! decisive word the name does not hold ("no", "not", "left") is an answer, never a heading, and
//! so is a phrase of more words than the name and one more: a name inside a sentence stays text.
//!
//! The default limit, 300, is measured on this table (the unit tests below hold it):
//!
//! | Heard | Name | Edits per thousand | Is |
//! |---|---|---|---|
//! | summery | summary | 142 | heading misheard |
//! | nots | notes | 200 | heading misheard |
//! | note | notes | 200 | heading misheard |
//! | সারাংস | সারাংশ | 166 | heading misheard |
//! | sommery | summary | 285 | heading misheard |
//! | none | notes | 400 | ordinary answer |
//! | not | notes | 400 | ordinary answer (and decisive) |
//! | sorry | summary | 571 | ordinary answer |
//! | no | notes | 600 | ordinary answer (and decisive) |
//! | yes | notes | 600 | ordinary answer |
//! | not cracked | notes | 636 | ordinary answer (and decisive) |
//! | left | notes | 1000 | ordinary answer (and decisive) |
//!
//! Words that are themselves close to a name ("summer" at 285, "noted" at 200) are asked about
//! too: a question the person dismisses, never a silent guess.

use crate::base::spoken::Spoken;
use crate::model::language::{Language, normal_form, normal_phrase};
use crate::model::layout::Layout;
use crate::model::question::QuestionKind;
use crate::model::words::{WordRange, words_of};
use crate::recognition::compare::Dispute;

/// Thousandths in a whole, for edits per thousand letters.
const THOUSANDTHS: u64 = 1_000;

/// Words a phrase may have beyond its name's and still be the name misheard ("some mary").
const EXTRA_WORDS_MAX: usize = 1;

/// The question a phrase said alone raises when it is a heading misheard: all its words, the
/// phrase as heard as option 0, the name as option 1. `None` when it is no such heading.
#[must_use]
pub fn near_heading(text: &str, language: &Language, layout: &Layout) -> Option<Dispute> {
    let name = near_name(text, language, layout)?;
    let end = u32::try_from(words_of(text).len()).ok()?;
    Some(Dispute {
        kind: QuestionKind::NearHeading,
        words: WordRange { start: 0, end },
        second: Spoken::new(name),
        recommended: None,
    })
}

/// True when the second hearing wrote, word for word, the name the first hearing is close to:
/// the heading is settled as the second wrote it, with no question.
#[must_use]
pub fn second_settles(first: &str, second: &str, language: &Language, layout: &Layout) -> bool {
    near_name(first, language, layout).is_some_and(|name| normal_phrase(second) == name)
}

/// The spoken name, in normal form, that a phrase alone is close to but not equal to: the
/// closest, and of equally close ones the first in the order of names.
fn near_name(text: &str, language: &Language, layout: &Layout) -> Option<String> {
    let limit = u64::from(language.near_heading().get());
    let phrase = normal_phrase(text);
    if limit == 0 || phrase.is_empty() || layout.field_named(language.code(), &phrase).is_some() {
        return None;
    }
    let decisive: Vec<String> = words_of(text)
        .into_iter()
        .filter(|word| language.is_decisive(word))
        .map(normal_form)
        .collect();
    let phrase_words = phrase.split(' ').count();
    let mut best: Option<(u64, &str)> = None;
    for (name, _) in layout.names_in(language.code()) {
        let name_words: Vec<&str> = name.split(' ').collect();
        let too_long = phrase_words > name_words.len().saturating_add(EXTRA_WORDS_MAX);
        let answers = decisive
            .iter()
            .any(|word| !name_words.contains(&word.as_str()));
        if too_long || answers {
            continue;
        }
        let distance = distance_permille(&phrase, name, limit);
        let closer = best.is_none_or(|(nearest, _)| distance < nearest);
        if distance > 0 && distance <= limit && closer {
            best = Some((distance, name));
        }
    }
    best.map(|(_, name)| name.to_owned())
}

/// Edits per thousand letters between two texts; `u64::MAX` when the difference in length alone
/// is beyond `limit`, so that a long sentence is never compared letter by letter.
#[must_use]
pub fn distance_permille(one: &str, other: &str, limit: u64) -> u64 {
    let one: Vec<char> = one.chars().collect();
    let other: Vec<char> = other.chars().collect();
    let longer = u64::try_from(one.len().max(other.len())).unwrap_or(u64::MAX);
    let per_thousand = |edits: u64| {
        edits
            .saturating_mul(THOUSANDTHS)
            .checked_div(longer)
            .unwrap_or(0)
    };
    let gap = u64::try_from(one.len().abs_diff(other.len())).unwrap_or(u64::MAX);
    if per_thousand(gap) > limit {
        return u64::MAX;
    }
    per_thousand(u64::from(edits(&one, &other)))
}

/// The fewest inserts, deletes and replacements of letters that turn one text into the other.
fn edits(one: &[char], other: &[char]) -> u32 {
    let mut previous: Vec<u32> = (0_u32..).take(other.len().saturating_add(1)).collect();
    for (row, letter) in (1_u32..).zip(one) {
        let mut current = Vec::with_capacity(previous.len());
        current.push(row);
        for (column, theirs) in other.iter().enumerate() {
            let above = |at: usize| previous.get(at).copied().unwrap_or(u32::MAX);
            let replace = above(column).saturating_add(u32::from(letter != theirs));
            let delete = above(column.saturating_add(1)).saturating_add(1);
            let insert = current
                .last()
                .copied()
                .unwrap_or(u32::MAX)
                .saturating_add(1);
            current.push(replace.min(delete).min(insert));
        }
        previous = current;
    }
    previous.last().copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{distance_permille, near_heading, second_settles};
    use crate::model::defaults::NEAR_HEADING_PERMILLE;
    use crate::model::language::{Language, LanguageDraft};
    use crate::model::layout::{FieldDraft, Layout, LayoutDraft};
    use crate::model::question::QuestionKind;
    use crate::model::script::Script;

    fn english() -> Language {
        let mut draft = LanguageDraft::new("en", &[Script::Latin]);
        draft.decisive = ["no", "not", "left", "right"].map(str::to_owned).to_vec();
        Language::check(&draft, &mut Vec::new())
    }

    fn layout() -> Layout {
        let named = |id: &str, name: &str| FieldDraft {
            names: vec![("en".to_owned(), name.to_owned())],
            ..FieldDraft::plain(id)
        };
        let draft = LayoutDraft {
            fields: vec![named("notes", "Notes"), named("summary", "Summary")],
        };
        Layout::check(&draft, &mut Vec::new())
    }

    // covers: REQ-HEAD-002
    #[test]
    fn the_default_limit_separates_misheard_headings_from_short_answers() {
        let limit = NEAR_HEADING_PERMILLE.default;
        let misheard = [
            ("summery", "summary", 142),
            ("nots", "notes", 200),
            ("note", "notes", 200),
            ("সারাংস", "সারাংশ", 166),
            ("sommery", "summary", 285),
        ];
        let answers = [
            ("none", "notes", 400),
            ("not", "notes", 400),
            ("sorry", "summary", 571),
            ("no", "notes", 600),
            ("yes", "notes", 600),
            ("not cracked", "notes", 636),
        ];
        for (heard, name, measured) in misheard {
            assert_eq!(distance_permille(heard, name, 1_000), measured, "{heard}");
            assert!(measured <= limit, "{heard} is asked about");
        }
        for (heard, name, measured) in answers {
            assert_eq!(distance_permille(heard, name, 1_000), measured, "{heard}");
            assert!(measured > limit, "{heard} stays an answer");
        }
        assert_eq!(distance_permille("left", "notes", 1_000), 1_000);
    }

    // covers: REQ-HEAD-001
    #[test]
    fn a_phrase_alone_close_to_a_name_is_asked_about() {
        let found = near_heading("Sommery.", &english(), &layout()).unwrap();
        assert_eq!(found.kind, QuestionKind::NearHeading);
        assert_eq!((found.words.start, found.words.end), (0, 1));
        assert_eq!(found.second.as_str(), "summary");
    }

    // covers: REQ-HEAD-003
    #[test]
    fn answers_exact_names_and_names_inside_sentences_are_not_asked_about() {
        for text in [
            "Not cracked.",
            "No.",
            "Left.",
            "Summary.",
            "notes",
            "The summary is short.",
            "The left window is cracked.",
            "",
        ] {
            assert_eq!(near_heading(text, &english(), &layout()), None, "{text}");
        }
    }

    // covers: REQ-HEAD-004
    #[test]
    fn a_limit_of_zero_never_asks() {
        let mut draft = LanguageDraft::new("en", &[Script::Latin]);
        draft.near_heading_permille = 0;
        let language = Language::check(&draft, &mut Vec::new());
        assert_eq!(near_heading("Sommery.", &language, &layout()), None);
    }

    // covers: REQ-HEAD-005
    #[test]
    fn a_second_hearing_with_the_exact_name_settles_it() {
        let (english, layout) = (english(), layout());
        assert!(second_settles("Sommery.", "Summary.", &english, &layout));
        assert!(!second_settles("Sommery.", "Summery.", &english, &layout));
        assert!(!second_settles("Summary.", "Summary.", &english, &layout));
        assert!(!second_settles("The pane.", "Summary.", &english, &layout));
    }

    #[test]
    fn a_long_sentence_is_not_compared_letter_by_letter() {
        let long = "word ".repeat(2_000);
        assert_eq!(distance_permille(&long, "summary", 300), u64::MAX);
    }
}
