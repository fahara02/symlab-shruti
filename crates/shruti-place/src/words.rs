//! The words a placer may place, in spoken order, cut into sentences. Words the person holds and
//! text the person typed are left out: they are theirs. Words of open questions stay in, as
//! heard; the core marks every item that touches them.

use std::collections::BTreeSet;

use shruti_core::{Board, Owner, PartNo, Source, normal_form};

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
