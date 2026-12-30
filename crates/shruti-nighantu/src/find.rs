//! Finding the terms in a text: the windows, the layers, and the choice among the matches.

use crate::choose::{self, Hit};
use crate::distance;
use crate::lexicon::{Entry, Lexicon};
use crate::text::{self, Forms, Word};
use crate::{
    FindSettings, Found, Kind, MAX_TERM_CHARS, MAX_TEXT_WORDS, NighantuError, Proposal, Work,
};

/// The score of an exact match.
const EXACT: u16 = 1000;
/// The score of a folded match.
const FOLDED: u16 = 950;
/// The score of an edit or transliteration match before the edits are taken off.
const NEAR: usize = 900;
/// The score of a sound match before the key's length is added.
const SOUND_BASE: usize = 450;
/// The score a letter of the sound key adds, up to [`SOUND_LETTERS`] letters.
const SOUND_LETTER: usize = 50;
/// The letters of the sound key that add to the score.
const SOUND_LETTERS: usize = 6;

/// A run of words of the text.
struct Window {
    /// Its first word.
    first: usize,
    /// Its words.
    size: usize,
    /// Its forms.
    forms: Forms,
}

/// One find in progress.
struct Search<'a> {
    /// The lexicon.
    lexicon: &'a Lexicon,
    /// The settings.
    settings: &'a FindSettings,
    /// The matches so far.
    hits: Vec<Hit>,
    /// The work so far.
    work: Work,
}

impl Lexicon {
    /// The proposals for `text`, in the order of the text. See the crate docs for the layers,
    /// the scores and the tie-breaking.
    ///
    /// # Errors
    ///
    /// [`NighantuError::TextTooLong`] past [`MAX_TEXT_WORDS`].
    pub fn find(
        &self,
        text: &str,
        settings: &FindSettings,
    ) -> Result<Vec<Proposal>, NighantuError> {
        Ok(self.find_counted(text, settings)?.proposals)
    }

    /// As [`Lexicon::find`], with the work done.
    ///
    /// # Errors
    ///
    /// [`NighantuError::TextTooLong`] past [`MAX_TEXT_WORDS`].
    pub fn find_counted(
        &self,
        text: &str,
        settings: &FindSettings,
    ) -> Result<Found, NighantuError> {
        let words = text::words(text, &self.units);
        if words.len() > MAX_TEXT_WORDS {
            return Err(NighantuError::TextTooLong { words: words.len() });
        }
        let mut search = Search {
            lexicon: self,
            settings,
            hits: Vec::new(),
            work: Work::default(),
        };
        for first in 0..words.len() {
            search.windows_at(&words, first);
        }
        let proposals = choose::proposals(self, settings, search.hits, (text, &words));
        Ok(Found {
            proposals,
            work: search.work,
        })
    }
}

impl Search<'_> {
    /// Compares every window that starts at word `first`.
    fn windows_at(&mut self, words: &[Word], first: usize) {
        for size in &self.lexicon.sizes {
            let end = first.saturating_add(*size);
            let Some(run) = words.get(first..end) else {
                break;
            };
            let window = Window {
                first,
                size: *size,
                forms: Forms::of(run),
            };
            self.compare(&window);
        }
    }

    /// Compares one window with every layer.
    fn compare(&mut self, window: &Window) {
        self.work.windows = self.work.windows.saturating_add(1);
        let layers = self.settings.layers;
        if layers.exact {
            self.exact(window);
        }
        if layers.folded {
            self.folded(window);
        }
        if layers.phonetic || layers.transliterated {
            self.sound(window);
        }
        if layers.edit {
            self.edit(window);
        }
    }

    /// The entry at `place`.
    fn entry(&self, place: usize) -> Option<&Entry> {
        self.lexicon.entries.get(place)
    }

    /// Keeps a match.
    fn hit(&mut self, window: &Window, place: usize, (score, kind): (u16, Kind)) {
        let Some(term) = self.entry(place).map(|entry| entry.term) else {
            return;
        };
        let prior = self.lexicon.terms.get(term).map_or(0, |found| found.prior);
        let (first, size) = (window.first, window.size);
        let entry = place;
        self.hits.push(Hit {
            first,
            size,
            term,
            prior,
            entry,
            score,
            kind,
        });
    }

    /// The entries listed under `key` in `map` whose word count is near the window's.
    fn listed(&self, places: Option<&Vec<usize>>, window: &Window, exact: bool) -> Vec<usize> {
        let fits = |entry: &Entry| {
            if exact {
                entry.words == window.size
            } else {
                entry.words.abs_diff(window.size) <= 1
            }
        };
        places
            .into_iter()
            .flatten()
            .copied()
            .filter(|place| self.entry(*place).is_some_and(fits))
            .collect()
    }

    /// The exact layer.
    fn exact(&mut self, window: &Window) {
        let places = self.lexicon.written.get(&window.forms.written);
        for place in self.listed(places, window, true) {
            self.hit(window, place, (EXACT, Kind::Exact));
        }
    }

    /// The folded layer.
    fn folded(&mut self, window: &Window) {
        let places = self.lexicon.folded.get(&window.forms.folded);
        for place in self.listed(places, window, false) {
            self.hit(window, place, (FOLDED, Kind::Folded));
        }
    }

    /// The phonetic and transliterated layers: the same sound key.
    fn sound(&mut self, window: &Window) {
        let places = self.lexicon.sounds.get(&window.forms.key);
        for place in self.listed(places, window, false) {
            let lexicon = self.lexicon;
            let Some(entry) = lexicon.entries.get(place) else {
                continue;
            };
            if let Some(scored) = sound_match(entry, window, self.settings, &mut self.work) {
                self.hit(window, place, scored);
            }
        }
    }

    /// The edit layer: the spellings within 2 units of the window's length, tested by their
    /// sketches, then by the distance.
    fn edit(&mut self, window: &Window) {
        let length = window.forms.units.len();
        if length == 0 || length > MAX_TERM_CHARS.saturating_add(2) {
            return;
        }
        let lexicon = self.lexicon;
        let lengths = &lexicon.lengths;
        let low = lengths.partition_point(|other| *other < length.saturating_sub(2));
        let high = lengths.partition_point(|other| *other <= length.saturating_add(2));
        for place in lexicon.by_length.get(low..high).unwrap_or_default() {
            self.edit_one(window, *place);
        }
    }

    /// Compares one spelling of the band with the window.
    fn edit_one(&mut self, window: &Window, place: usize) {
        self.work.band_checks = self.work.band_checks.saturating_add(1);
        let lexicon = self.lexicon;
        let Some(entry) = lexicon.entries.get(place) else {
            return;
        };
        let (term, heard) = (&entry.forms, &window.forms);
        let limit = threshold(term.units.len());
        let differ = usize::try_from((term.signature ^ heard.signature).count_ones());
        let close = differ.is_ok_and(|bits| bits <= limit.saturating_mul(2))
            && term.units.len().abs_diff(heard.units.len()) <= limit
            && entry.words.abs_diff(window.size) <= 1
            && term.fixed == heard.fixed;
        if limit == 0 || !close {
            return;
        }
        self.work.distance_runs = self.work.distance_runs.saturating_add(1);
        let found = distance::within(&term.units, &heard.units, limit, &mut self.work.cells);
        if let Some(edits) = found.filter(|edits| *edits > 0) {
            let distance = u8::try_from(edits).unwrap_or(u8::MAX);
            let score = near_score(edits, term.units.len());
            self.hit(window, place, (score, Kind::Edit { distance }));
        }
    }
}

/// The score and kind of a spelling with the window's sound key, if its layer is compared.
fn sound_match(
    entry: &Entry,
    window: &Window,
    settings: &FindSettings,
    work: &mut Work,
) -> Option<(u16, Kind)> {
    if entry.forms.fixed != window.forms.fixed {
        return None;
    }
    let crossed = entry.forms.bengali != window.forms.bengali;
    if !crossed {
        return settings
            .layers
            .phonetic
            .then(|| (sound_score(&entry.forms.key), Kind::Phonetic));
    }
    if !settings.layers.transliterated {
        return None;
    }
    let term: Vec<char> = entry.forms.latin.chars().collect();
    let heard: Vec<char> = window.forms.latin.chars().collect();
    work.distance_runs = work.distance_runs.saturating_add(1);
    let limit = threshold(term.len());
    let score = match distance::within(&term, &heard, limit, &mut work.cells) {
        Some(edits) => near_score(edits, term.len()),
        None => sound_score(&entry.forms.key),
    };
    Some((score, Kind::Transliterated))
}

/// The edits allowed for a term of `length` units (or letters).
const fn threshold(length: usize) -> usize {
    match length {
        0..=3 => 0,
        4..=6 => 1,
        _ => 2,
    }
}

/// 900 less a thousandth for each thousandth of the term edited.
fn near_score(edits: usize, length: usize) -> u16 {
    let taken = edits
        .saturating_mul(1000)
        .checked_div(length)
        .unwrap_or(NEAR);
    u16::try_from(NEAR.saturating_sub(taken)).unwrap_or(0)
}

/// 450 and 50 for each letter of the key, up to 6.
fn sound_score(key: &str) -> u16 {
    let letters = key.chars().count().min(SOUND_LETTERS);
    let score = SOUND_BASE.saturating_add(SOUND_LETTER.saturating_mul(letters));
    u16::try_from(score).unwrap_or(0)
}
