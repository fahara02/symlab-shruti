//! Matching a phrase against the spoken command patterns of its language. A phrase is a command
//! only when the whole of it fits a pattern: the pattern's prefix, then heard words (and for a
//! change, the middle words between two runs of heard words). The heard words are given back as
//! ranges of the phrase's own words, so that what a command writes is made of heard words.

use crate::model::form::{CommandPattern, VoiceCommand};
use crate::model::language::{normal_form, normal_phrase};
use crate::model::words::{WordRange, words_of};

/// A phrase that fits a pattern, with the heard words it carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Matched {
    /// The command.
    pub command: VoiceCommand,
    /// The heard words after the prefix; for a change, the words before the middle.
    pub first: WordRange,
    /// For a change, the heard words after the middle; empty otherwise.
    pub second: WordRange,
}

/// A pattern as checked: its prefix and middle in normal form, split into words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedPattern {
    /// The command.
    pub command: VoiceCommand,
    /// The prefix's words.
    pub prefix: Vec<String>,
    /// The middle's words; empty for commands other than a change.
    pub middle: Vec<String>,
}

impl CheckedPattern {
    /// The pattern with its words in normal form.
    #[must_use]
    pub fn of(pattern: &CommandPattern) -> CheckedPattern {
        let split = |text: &str| -> Vec<String> {
            normal_phrase(text)
                .split_whitespace()
                .map(str::to_owned)
                .collect()
        };
        CheckedPattern {
            command: pattern.command,
            prefix: split(&pattern.prefix),
            middle: split(&pattern.middle),
        }
    }

    /// The pattern as read back from bytes, split at single spaces and not put in normal form,
    /// so that a pattern not in normal form is seen by the check instead of being mended.
    #[must_use]
    pub fn raw(pattern: &CommandPattern) -> CheckedPattern {
        let split = |text: &str| -> Vec<String> {
            if text.is_empty() {
                return Vec::new();
            }
            text.split(' ').map(str::to_owned).collect()
        };
        CheckedPattern {
            command: pattern.command,
            prefix: split(&pattern.prefix),
            middle: split(&pattern.middle),
        }
    }

    /// The pattern as the host would write it, its words in normal form.
    #[must_use]
    pub fn written(&self) -> CommandPattern {
        CommandPattern {
            command: self.command,
            prefix: self.prefix.join(" "),
            middle: self.middle.join(" "),
        }
    }
}

/// The first pattern, in the order of the settings, that the whole phrase fits.
#[must_use]
pub fn match_patterns(patterns: &[CheckedPattern], text: &str) -> Option<Matched> {
    let words: Vec<(u32, String)> = (0_u32..)
        .zip(words_of(text))
        .map(|(index, word)| (index, normal_form(word)))
        .filter(|(_, normal)| !normal.is_empty())
        .collect();
    patterns
        .iter()
        .find_map(|pattern| match_one(pattern, &words))
}

/// The phrase's words fitted to one pattern.
fn match_one(pattern: &CheckedPattern, words: &[(u32, String)]) -> Option<Matched> {
    if pattern.prefix.is_empty() {
        return None;
    }
    let rest = strip(words, &pattern.prefix)?;
    if pattern.middle.is_empty() {
        let first = range_of(rest)?;
        let second = WordRange::default();
        let command = pattern.command;
        return Some(Matched {
            command,
            first,
            second,
        });
    }
    let (before, after) = split_at_middle(rest, &pattern.middle)?;
    Some(Matched {
        command: pattern.command,
        first: range_of(before)?,
        second: range_of(after)?,
    })
}

/// The words after `start`, when the words begin with it.
fn strip<'a>(words: &'a [(u32, String)], start: &[String]) -> Option<&'a [(u32, String)]> {
    let head = words.get(..start.len())?;
    let fits = head
        .iter()
        .zip(start)
        .all(|((_, word), wanted)| word == wanted);
    fits.then(|| words.get(start.len()..)).flatten()
}

/// Words of a phrase: each word's position and its normal form.
type Words<'a> = &'a [(u32, String)];

/// The words before and after the first place the middle stands with a word on each side.
fn split_at_middle<'a>(words: Words<'a>, middle: &[String]) -> Option<(Words<'a>, Words<'a>)> {
    for at in 1..words.len() {
        let Some(after) = words.get(at..).and_then(|tail| strip(tail, middle)) else {
            continue;
        };
        if !after.is_empty() {
            return Some((words.get(..at)?, after));
        }
    }
    None
}

/// The range from the first to the last of some words; `None` when there are none.
fn range_of(words: &[(u32, String)]) -> Option<WordRange> {
    let (start, _) = words.first()?;
    let (last, _) = words.last()?;
    Some(WordRange {
        start: *start,
        end: last.checked_add(1)?,
    })
}

#[cfg(test)]
mod tests {
    use super::{CheckedPattern, match_patterns};
    use crate::model::form::{CommandPattern, VoiceCommand};
    use crate::model::words::WordRange;

    fn patterns() -> Vec<CheckedPattern> {
        let pattern = |command, prefix: &str, middle: &str| {
            CheckedPattern::of(&CommandPattern {
                command,
                prefix: prefix.to_owned(),
                middle: middle.to_owned(),
            })
        };
        vec![
            pattern(VoiceCommand::CorrectLast, "No", ""),
            pattern(VoiceCommand::Change, "change", "to"),
            pattern(VoiceCommand::GoTo, "go to", ""),
        ]
    }

    #[test]
    fn a_whole_phrase_fits_and_its_words_are_ranges() {
        let found = match_patterns(&patterns(), "No, left.").unwrap();
        assert_eq!(found.command, VoiceCommand::CorrectLast);
        assert_eq!(found.first, WordRange { start: 1, end: 2 });
        let found = match_patterns(&patterns(), "change the left to the right").unwrap();
        assert_eq!(found.first, WordRange { start: 1, end: 3 });
        assert_eq!(found.second, WordRange { start: 4, end: 6 });
    }

    #[test]
    fn a_pattern_without_its_words_or_inside_a_phrase_is_no_command() {
        assert_eq!(match_patterns(&patterns(), "no"), None);
        assert_eq!(match_patterns(&patterns(), "change to right"), None);
        assert_eq!(match_patterns(&patterns(), "change left to"), None);
        assert_eq!(match_patterns(&patterns(), "please go to notes"), None);
    }
}
