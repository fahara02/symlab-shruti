//! The words a placer may place, in spoken order, cut into sentences. Words the person holds and
//! text the person typed are left out: they are theirs. Words of open questions stay in, as
//! heard; the core marks every item that touches them.

use std::collections::BTreeSet;

use shruti_core::{
    Board, Dictation, Evidence, JOIN_PAUSE_MS, Join, JoinReason, Owner, PartNo, Source, normal_form,
};

/// A word and where it was heard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// Its source and position there.
    pub source: Source,
    /// Its position in the source.
    pub index: u32,
    /// Its normal form, for matching headings, terms and values.
    pub normal: String,
    /// The part it belongs to: its own, or the part an answer stands in.
    pub part: PartNo,
    /// It ends a sentence: it ends in `.`, `?`, `!`, `;`, `:`, `।` or `॥`.
    pub ends_sentence: bool,
}

/// Characters that end a sentence when a word ends with one. The danda and double danda end a
/// sentence in Bangla and Hindi as `.` does in English.
const SENTENCE_ENDS: [char; 7] = ['.', '?', '!', ';', ':', '\u{0964}', '\u{0965}'];

/// The words a placer may place, in spoken order.
#[must_use]
pub fn free_words(board: &Board) -> Vec<Word> {
    let persons = persons_words(board);
    board
        .reading()
        .into_iter()
        .filter(|key| !persons.contains(key))
        .filter_map(|(source, index)| word_at(board, source, index))
        .collect()
}

/// One word, unless it is the person's text.
fn word_at(board: &Board, source: Source, index: u32) -> Option<Word> {
    let text = board.sources.get(source)?;
    if text.persons {
        return None;
    }
    let spoken = text.words.get(usize::try_from(index).ok()?)?.as_str();
    let part = match source {
        Source::Part(part) => part,
        Source::Amendment(_) => text.answers?,
    };
    let ends_sentence = spoken.ends_with(SENTENCE_ENDS);
    Some(Word {
        source,
        index,
        normal: normal_form(spoken),
        part,
        ends_sentence,
    })
}

/// Words in items of the person's.
fn persons_words(board: &Board) -> BTreeSet<(Source, u32)> {
    let items = board
        .items
        .iter()
        .filter(|item| item.owner == Owner::Person);
    let spans = items.flat_map(|item| item.spans.iter());
    spans
        .flat_map(|span| (span.words.start..span.words.end).map(move |word| (span.source, word)))
        .collect()
}

/// The words cut into sentences: at a sentence's end, and where one part ends.
#[must_use]
pub fn sentences(words: &[Word]) -> Vec<&[Word]> {
    let mut sentences = Vec::new();
    let mut start = 0;
    for (index, word) in words.iter().enumerate() {
        let next_part = words.get(index.saturating_add(1)).map(|next| next.part);
        if word.ends_sentence || next_part != Some(word.part) {
            let end = index.saturating_add(1);
            sentences.extend(words.get(start..end));
            start = end;
        }
    }
    sentences
}

/// A sentence and whether it starts where the joining rule was unsure.
pub(crate) type Sentence<'a> = (&'a [Word], bool);

/// The words cut into sentences by the language's grammar (`Language::joint`): at a stop, unless
/// the word before it cannot end a sentence; and where one part ends, only when the next part
/// does not go on the sentence. Words whose language is not known are cut as `sentences` cuts
/// them.
pub(crate) fn sentences_by_grammar<'a>(
    dictation: &Dictation,
    words: &'a [Word],
    glue: &BTreeSet<(Source, u32)>,
) -> Vec<Sentence<'a>> {
    let mut found = Vec::new();
    let mut start = 0;
    let mut unsure = false;
    for (index, word) in words.iter().enumerate() {
        let after = index.saturating_add(1);
        let Some(next) = words.get(after) else {
            break;
        };
        let new_part = next.part != word.part;
        if !word.ends_sentence && !new_part {
            continue;
        }
        let left = words.get(start..after).unwrap_or_default();
        let right = first_sentence(words.get(after..).unwrap_or_default());
        if new_part && text_command_between(left, right, glue) {
            continue;
        }
        let join = joint(dictation, left, right);
        let cut = match join {
            Some((Join::One, JoinReason::LeftCannotEnd)) => false,
            Some((Join::One, _)) => !new_part,
            Some((Join::Two | Join::Unsure, _)) | None => true,
        };
        if cut {
            found.push((left, unsure));
            start = after;
            unsure = new_part && matches!(join, Some((Join::Unsure, _)));
        }
    }
    if let Some(rest) = words.get(start..).filter(|rest| !rest.is_empty()) {
        found.push((rest, unsure));
    }
    found
}

/// A text command ("new line", "full stop") is part of the item's text: when the part that
/// ends `left`, or `right`, is one, they are never cut apart.
fn text_command_between(left: &[Word], right: &[Word], glue: &BTreeSet<(Source, u32)>) -> bool {
    let glued = |run: &[Word]| {
        !run.is_empty()
            && run
                .iter()
                .all(|word| glue.contains(&(word.source, word.index)))
    };
    let last_part = left.last().map(|word| word.part);
    let in_last = left
        .iter()
        .rev()
        .take_while(|word| Some(word.part) == last_part)
        .count();
    let tail = left
        .get(left.len().saturating_sub(in_last)..)
        .unwrap_or_default();
    glued(tail) || glued(right)
}

/// The words up to the first that ends a sentence, in its part.
fn first_sentence(words: &[Word]) -> &[Word] {
    let part = words.first().map(|word| word.part);
    let end = words
        .iter()
        .position(|word| word.ends_sentence || Some(word.part) != part)
        .map_or(words.len(), |at| {
            let stop = words
                .get(at)
                .is_some_and(|word| word.ends_sentence && Some(word.part) == part);
            if stop { at.saturating_add(1) } else { at }
        });
    words.get(..end).unwrap_or_default()
}

/// The joining rule for two runs of words of one language; `None` when their language is not
/// known or differs.
fn joint(dictation: &Dictation, left: &[Word], right: &[Word]) -> Option<(Join, JoinReason)> {
    let board = dictation.board();
    let (last, first) = (left.last()?, right.first()?);
    let code_of = |word: &Word| {
        board
            .sources
            .get(word.source)
            .map(|text| text.language.clone())
    };
    let code = code_of(last)?;
    if code_of(first)? != code {
        return None;
    }
    let language = dictation.settings().language(&code)?;
    let left_text = written(board, left);
    let right_text = written(board, right);
    let cased = left_text
        .chars()
        .chain(right_text.chars())
        .any(char::is_uppercase);
    let paused = paused(dictation, last, first);
    let joint = language.joint(&left_text, &right_text, Evidence { cased, paused });
    Some((joint.join, joint.reason))
}

/// The words as heard, with a space between.
fn written(board: &Board, words: &[Word]) -> String {
    let heard = words.iter().filter_map(|word| {
        let text = board.sources.get(word.source)?;
        text.words
            .get(usize::try_from(word.index).ok()?)
            .map(|spoken| spoken.as_str().to_owned())
    });
    heard.collect::<Vec<String>>().join(" ")
}

/// Whether the speaker paused at least `JOIN_PAUSE_MS` between two words, when both have word
/// times.
fn paused(dictation: &Dictation, last: &Word, first: &Word) -> Option<bool> {
    let board = dictation.board();
    let time = |word: &Word| {
        let text = board.sources.get(word.source)?;
        text.times.get(usize::try_from(word.index).ok()?).copied()
    };
    let (before, after) = (time(last)?, time(first)?);
    let gap = after.from.0.saturating_sub(before.to.0);
    let rate = u64::from(dictation.settings().sample_rate().0).max(1);
    let millis = gap.saturating_mul(1_000).checked_div(rate)?;
    Some(millis >= JOIN_PAUSE_MS)
}
