//! The choice among the matches: the best candidate of each window, the windows that win over
//! those they overlap, and the numbers, units and patterns next to each.

use std::cmp::{Ordering, Reverse};

use crate::lexicon::Lexicon;
use crate::quantity::Piece;
use crate::text::Word;
use crate::{Attached, AttachedKind, Candidate, FindSettings, Kind, Proposal};

/// One spelling matched by one window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Hit {
    /// The window's first word.
    pub(crate) first: usize,
    /// The window's words.
    pub(crate) size: usize,
    /// The term's place.
    pub(crate) term: usize,
    /// The term's prior.
    pub(crate) prior: u32,
    /// The entry's place.
    pub(crate) entry: usize,
    /// The score.
    pub(crate) score: u16,
    /// How it matched.
    pub(crate) kind: Kind,
}

impl Hit {
    /// The order of candidates for one window: score, prior, kind, term, spelling.
    fn rank(&self) -> (Reverse<u16>, Reverse<u32>, Kind, usize, usize) {
        (
            Reverse(self.score),
            Reverse(self.prior),
            self.kind,
            self.term,
            self.entry,
        )
    }

    /// The order within the prior band: prior, then as [`Hit::rank`].
    fn prior_rank(&self) -> (Reverse<u32>, Reverse<u16>, Kind, usize, usize) {
        (
            Reverse(self.prior),
            Reverse(self.score),
            self.kind,
            self.term,
            self.entry,
        )
    }
}

/// A window with its candidates, best first.
struct Span {
    /// Its first word.
    first: usize,
    /// The word after its last.
    after: usize,
    /// Its first character.
    start: usize,
    /// The character after its last.
    end: usize,
    /// Its candidates, best first; never empty.
    candidates: Vec<Hit>,
}

impl Span {
    /// The span of a hit's window, with that hit as its only candidate.
    fn new(hit: Hit, words: &[Word]) -> Span {
        let after = hit.first.saturating_add(hit.size);
        let last = after.saturating_sub(1);
        Span {
            first: hit.first,
            after,
            start: words.get(hit.first).map_or(0, |word| word.start),
            end: words.get(last).map_or(0, |word| word.end),
            candidates: vec![hit],
        }
    }

    /// The highest score of its candidates.
    fn top_score(&self) -> u16 {
        self.candidates
            .iter()
            .map(|hit| hit.score)
            .max()
            .unwrap_or(0)
    }

    /// True when the two spans share a word.
    fn overlaps(&self, other: &Span) -> bool {
        self.first < other.after && other.first < self.after
    }

    /// Ranks the candidates: by [`Hit::rank`], then those within `band` of the best by prior.
    fn rank(&mut self, band: u16) {
        self.candidates.sort_unstable_by_key(Hit::rank);
        let top = self.top_score();
        let near = self
            .candidates
            .iter()
            .take_while(|hit| hit.score.saturating_add(band) >= top)
            .count();
        if let Some(head) = self.candidates.get_mut(..near) {
            head.sort_unstable_by_key(Hit::prior_rank);
        }
    }
}

/// The proposals from every match of a text's windows: per window and term the best match, at
/// least the settings' score, the windows that win over those they overlap, in the order of
/// the text, each with the numbers, units and patterns next to it.
pub(crate) fn proposals(
    lexicon: &Lexicon,
    settings: &FindSettings,
    mut hits: Vec<Hit>,
    (text, words): (&str, &[Word]),
) -> Vec<Proposal> {
    hits.retain(|hit| hit.score >= settings.min_score_permille);
    hits.sort_unstable_by_key(|hit| (hit.first, hit.size, hit.term, hit.rank()));
    hits.dedup_by_key(|hit| (hit.first, hit.size, hit.term));
    let mut spans = spans(hits, words, settings.prior_band_permille);
    spans.sort_by(window_order);
    let mut chosen: Vec<Span> = Vec::new();
    for span in spans {
        if chosen.len() >= settings.max_proposals {
            break;
        }
        if chosen.iter().all(|kept| !kept.overlaps(&span)) {
            chosen.push(span);
        }
    }
    chosen.sort_by_key(|span| span.start);
    let attached = attach(&chosen, words, text);
    chosen
        .iter()
        .zip(attached)
        .filter_map(|(span, attached)| proposal(lexicon, settings, span, (text, attached)))
        .collect()
}

/// The hits (sorted by window) gathered by window, each window's candidates ranked.
fn spans(hits: Vec<Hit>, words: &[Word], band: u16) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    for hit in hits {
        let after = hit.first.saturating_add(hit.size);
        match spans.last_mut() {
            Some(span) if span.first == hit.first && span.after == after => {
                span.candidates.push(hit);
            }
            Some(_) | None => spans.push(Span::new(hit, words)),
        }
    }
    for span in &mut spans {
        span.rank(band);
    }
    spans
}

/// The order of windows that overlap: top score, then the longer span, then the earlier.
fn window_order(left: &Span, right: &Span) -> Ordering {
    let length = |span: &Span| span.end.saturating_sub(span.start);
    right
        .top_score()
        .cmp(&left.top_score())
        .then_with(|| length(right).cmp(&length(left)))
        .then_with(|| left.start.cmp(&right.start))
}

/// For each chosen span (in the order of the text), the fixed words next to it: those right
/// after it, or when none, those right before it; a word goes to the first span that takes it.
fn attach(chosen: &[Span], words: &[Word], text: &str) -> Vec<Vec<Attached>> {
    let mut taken = vec![false; words.len()];
    for span in chosen {
        for slot in taken.iter_mut().take(span.after).skip(span.first) {
            *slot = true;
        }
    }
    chosen
        .iter()
        .map(|span| {
            let places = take_near(span, words, &mut taken);
            places
                .iter()
                .filter_map(|at| attached(words.get(*at)?, text))
                .collect()
        })
        .collect()
}

/// The places of the free fixed words right after the span, or when none, right before it;
/// marks them taken.
fn take_near(span: &Span, words: &[Word], taken: &mut [bool]) -> Vec<usize> {
    let free = |taken: &[bool], at: usize| {
        let fixed = words.get(at).is_some_and(|word| word.piece != Piece::Plain);
        fixed && taken.get(at) == Some(&false)
    };
    let mut places: Vec<usize> = (span.after..words.len())
        .take_while(|at| free(taken, *at))
        .collect();
    if places.is_empty() {
        places = (0..span.first)
            .rev()
            .take_while(|at| free(taken, *at))
            .collect();
        places.reverse();
    }
    for at in &places {
        if let Some(slot) = taken.get_mut(*at) {
            *slot = true;
        }
    }
    places
}

/// A fixed word as given.
fn attached(word: &Word, text: &str) -> Option<Attached> {
    let kind = match word.piece {
        Piece::Number => AttachedKind::Number,
        Piece::Unit => AttachedKind::Unit,
        Piece::Pattern => AttachedKind::Pattern,
        Piece::Plain => return None,
    };
    let length = word.end.saturating_sub(word.start);
    Some(Attached {
        span: (word.start, word.end),
        text: text.chars().skip(word.start).take(length).collect(),
        kind,
    })
}

/// The proposal of a chosen window.
fn proposal(
    lexicon: &Lexicon,
    settings: &FindSettings,
    span: &Span,
    (text, attached): (&str, Vec<Attached>),
) -> Option<Proposal> {
    let best = candidate(lexicon, span.candidates.first()?)?;
    let others = span
        .candidates
        .iter()
        .skip(1)
        .take(settings.max_others)
        .filter_map(|hit| candidate(lexicon, hit))
        .collect();
    let length = span.end.saturating_sub(span.start);
    Some(Proposal {
        span: (span.start, span.end),
        heard: text.chars().skip(span.start).take(length).collect(),
        term_id: best.term_id,
        term_text: best.term_text,
        matched: best.matched,
        score_permille: best.score_permille,
        kind: best.kind,
        others,
        attached,
    })
}

/// The candidate of a hit.
fn candidate(lexicon: &Lexicon, hit: &Hit) -> Option<Candidate> {
    let entry = lexicon.entries.get(hit.entry)?;
    let term = lexicon.terms.get(hit.term)?;
    Some(Candidate {
        term_id: term.id.clone(),
        term_text: term.text.clone(),
        matched: entry.spelling.clone(),
        score_permille: hit.score,
        kind: hit.kind,
    })
}
