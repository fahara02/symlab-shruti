//! The terms, checked, and the index built from them.

use std::collections::BTreeMap;

use crate::quantity::Units;
use crate::text::{self, Forms};
use crate::{MAX_ALIASES, MAX_TERM_CHARS, MAX_TERM_WORDS, MAX_TERMS, NighantuError, Term};

/// One spelling of a term (its text or an alias) in every form it is compared in.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    /// The term's place in [`Lexicon::terms`].
    pub(crate) term: usize,
    /// The spelling as given.
    pub(crate) spelling: String,
    /// Its words.
    pub(crate) words: usize,
    /// Its forms.
    pub(crate) forms: Forms,
}

/// A checked list of terms and its index. Built once, read by any number of finds.
#[derive(Clone, Debug)]
pub struct Lexicon {
    /// The terms, sorted by id.
    pub(crate) terms: Vec<Term>,
    /// Every spelling: by term (in id order), the text first, then the aliases as given.
    pub(crate) entries: Vec<Entry>,
    /// Entries by their written words.
    pub(crate) written: BTreeMap<String, Vec<usize>>,
    /// Entries by their folded form.
    pub(crate) folded: BTreeMap<String, Vec<usize>>,
    /// Entries by their sound key (keys of at least two letters, terms of at least 3 units).
    pub(crate) sounds: BTreeMap<String, Vec<usize>>,
    /// Entries of at least 4 units, by length in units and then place.
    pub(crate) by_length: Vec<usize>,
    /// The length in units of each entry of `by_length`.
    pub(crate) lengths: Vec<usize>,
    /// The window sizes worth comparing, smallest first.
    pub(crate) sizes: Vec<usize>,
    /// The units read after numbers.
    pub(crate) units: Units,
}

impl Lexicon {
    /// Checks the terms and builds the index, with the [`DEFAULT_UNITS`](crate::DEFAULT_UNITS).
    /// The order of the terms changes nothing but which error is reported when several terms
    /// are wrong.
    ///
    /// # Errors
    ///
    /// As [`Lexicon::with_units`].
    pub fn new(terms: &[Term]) -> Result<Lexicon, NighantuError> {
        Lexicon::with_units(terms, &[])
    }

    /// As [`Lexicon::new`], reading `units` as units too, besides the defaults. A unit is
    /// matched in any case, only right after a number, and must be followed by a separator.
    ///
    /// # Errors
    ///
    /// [`NighantuError::TooManyUnits`] past [`MAX_UNITS`](crate::MAX_UNITS) and
    /// [`NighantuError::BadUnit`];
    /// [`NighantuError::TooManyTerms`] past [`MAX_TERMS`]; [`NighantuError::EmptyId`],
    /// [`NighantuError::DuplicateId`]; [`NighantuError::TooManyAliases`] past [`MAX_ALIASES`];
    /// [`NighantuError::TooLong`] for an id or a spelling past [`MAX_TERM_CHARS`];
    /// [`NighantuError::EmptySpelling`] and [`NighantuError::TooManyWords`] (past
    /// [`MAX_TERM_WORDS`]) for a spelling.
    pub fn with_units(terms: &[Term], units: &[&str]) -> Result<Lexicon, NighantuError> {
        let units = Units::new(units)?;
        if terms.len() > MAX_TERMS {
            return Err(NighantuError::TooManyTerms { terms: terms.len() });
        }
        if let Some(index) = terms.iter().position(|term| term.id.is_empty()) {
            return Err(NighantuError::EmptyId { index });
        }
        let mut sorted = terms.to_vec();
        sorted.sort_by(|left, right| left.id.cmp(&right.id));
        if let Some(id) = repeated_id(&sorted) {
            return Err(NighantuError::DuplicateId { id });
        }
        let entries = entries(&sorted, &units)?;
        Ok(index(sorted, entries, units))
    }

    /// The terms, sorted by id.
    #[must_use]
    pub fn terms(&self) -> &[Term] {
        &self.terms
    }
}

/// The first id that two terms of a list sorted by id share.
fn repeated_id(sorted: &[Term]) -> Option<String> {
    sorted.windows(2).find_map(|pair| match pair {
        [left, right] if left.id == right.id => Some(left.id.clone()),
        _ => None,
    })
}

/// Every spelling of the terms, checked, in order.
fn entries(sorted: &[Term], units: &Units) -> Result<Vec<Entry>, NighantuError> {
    let mut entries = Vec::new();
    for (place, term) in sorted.iter().enumerate() {
        check_term(term)?;
        for spelling in std::iter::once(&term.text).chain(term.aliases.iter()) {
            entries.push(entry((place, term), spelling, units)?);
        }
    }
    Ok(entries)
}

/// Checks a term's id and alias count.
fn check_term(term: &Term) -> Result<(), NighantuError> {
    let chars = term.id.chars().count();
    if chars > MAX_TERM_CHARS {
        let id = term.id.chars().take(MAX_TERM_CHARS).collect();
        return Err(NighantuError::TooLong { id, chars });
    }
    if term.aliases.len() > MAX_ALIASES {
        let (id, aliases) = (term.id.clone(), term.aliases.len());
        return Err(NighantuError::TooManyAliases { id, aliases });
    }
    Ok(())
}

/// One spelling of a term, checked, in every form.
fn entry(
    (place, term): (usize, &Term),
    spelling: &str,
    units: &Units,
) -> Result<Entry, NighantuError> {
    let id = || term.id.clone();
    let chars = spelling.chars().count();
    if chars > MAX_TERM_CHARS {
        return Err(NighantuError::TooLong { id: id(), chars });
    }
    let words = text::words(spelling, units);
    if words.is_empty() {
        return Err(NighantuError::EmptySpelling { id: id() });
    }
    if words.len() > MAX_TERM_WORDS {
        return Err(NighantuError::TooManyWords {
            id: id(),
            words: words.len(),
        });
    }
    Ok(Entry {
        term: place,
        spelling: spelling.to_owned(),
        words: words.len(),
        forms: Forms::of(&words),
    })
}

/// Builds the maps and the length order over the entries.
fn index(terms: Vec<Term>, entries: Vec<Entry>, units: Units) -> Lexicon {
    let mut lexicon = Lexicon {
        units,
        terms,
        entries: Vec::new(),
        written: BTreeMap::new(),
        folded: BTreeMap::new(),
        sounds: BTreeMap::new(),
        by_length: Vec::new(),
        lengths: Vec::new(),
        sizes: Vec::new(),
    };
    for (place, entry) in entries.iter().enumerate() {
        let forms = &entry.forms;
        add(&mut lexicon.written, &forms.written, place);
        add(&mut lexicon.folded, &forms.folded, place);
        if forms.key.chars().count() >= 2 && forms.units.len() >= 3 {
            add(&mut lexicon.sounds, &forms.key, place);
        }
        let low = entry.words.saturating_sub(1).max(1);
        lexicon.sizes.extend(low..=entry.words.saturating_add(1));
    }
    lexicon.sizes.sort_unstable();
    lexicon.sizes.dedup();
    let mut by_length: Vec<(usize, usize)> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.forms.units.len() >= 4)
        .map(|(place, entry)| (entry.forms.units.len(), place))
        .collect();
    by_length.sort_unstable();
    lexicon.lengths = by_length.iter().map(|(length, _)| *length).collect();
    lexicon.by_length = by_length.into_iter().map(|(_, place)| place).collect();
    lexicon.entries = entries;
    lexicon
}

/// Adds an entry under a key.
fn add(map: &mut BTreeMap<String, Vec<usize>>, key: &str, place: usize) {
    map.entry(key.to_owned()).or_default().push(place);
}
