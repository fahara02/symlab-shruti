//! Applying the forms a placer asks for. Each must lie inside one of its item's spans, overlap no
//! other form of the item, and be a rule that applies to its words in their language; then the
//! core writes what the rule writes. A form that fails any of this refuses the whole placement.
//!
//! A phrase that is, as a whole, a text command of its language ("new line", "full stop") gets
//! its form by the core itself in the item that holds all of its words: the words stay, as heard,
//! and the text shows the mark, with the words as its source.

use crate::base::spoken::Spoken;
use crate::model::answer::Proposal;
use crate::model::form::{Form, ProposedForm};
use crate::model::item::Item;
use crate::model::outcome::PlacementFault;
use crate::model::settings::Settings;
use crate::model::words::{Source, Span};
use crate::placement::board::Board;
use crate::placement::rules::apply;
use crate::placement::sources::WordState;

/// Applies every proposed form to its item and rebuilds the items' texts.
pub fn apply_forms(
    board: &Board,
    proposal: &Proposal,
    (items, settings): (&mut [Item], &Settings),
) -> Result<(), PlacementFault> {
    let form_count = u64::try_from(proposal.forms.len()).unwrap_or(u64::MAX);
    if form_count > settings.limits().items_max {
        return Err(PlacementFault::TooMany);
    }
    for proposed in &proposal.forms {
        let index = usize::try_from(proposed.item).map_err(|_| PlacementFault::FormOutsideItem)?;
        let item = items
            .get_mut(index)
            .ok_or(PlacementFault::FormOutsideItem)?;
        let form = form_for(board, proposed, (item, settings))?;
        item.forms.push(form);
    }
    for item in items.iter_mut() {
        let marks = text_marks(board, item, settings);
        item.forms.extend(marks);
    }
    for item in items.iter_mut().filter(|item| !item.forms.is_empty()) {
        item.forms.sort_by_key(|form| form.span);
        let text = board.sources.text_with_forms(&item.spans, &item.forms);
        item.text = Spoken::new(text.ok_or(PlacementFault::SpanOutOfRange)?);
    }
    Ok(())
}

/// The form for one request, once its place and its rule are checked.
fn form_for(
    board: &Board,
    proposed: &ProposedForm,
    (item, settings): (&Item, &Settings),
) -> Result<Form, PlacementFault> {
    let span = proposed.span;
    if span.words.is_empty() || !inside(&item.spans, span) {
        return Err(PlacementFault::FormOutsideItem);
    }
    if item.forms.iter().any(|form| overlaps(form.span, span)) {
        return Err(PlacementFault::FormOutsideItem);
    }
    let text = board
        .sources
        .get(span.source)
        .ok_or(PlacementFault::SourceGone)?;
    let language = settings
        .language(&text.language)
        .ok_or(PlacementFault::RuleDoesNotApply)?;
    let start = usize::try_from(span.words.start).map_err(|_| PlacementFault::SpanOutOfRange)?;
    let end = usize::try_from(span.words.end).map_err(|_| PlacementFault::SpanOutOfRange)?;
    let words: Vec<&str> = text
        .words
        .get(start..end)
        .ok_or(PlacementFault::SpanOutOfRange)?
        .iter()
        .map(Spoken::as_str)
        .collect();
    let written = apply(proposed.rule, &words, language).ok_or(PlacementFault::RuleDoesNotApply)?;
    Ok(Form {
        rule: proposed.rule,
        span,
        written: Spoken::new(written),
    })
}

/// The forms of the text commands whose whole phrase an item holds, live and not yet under a form.
fn text_marks(board: &Board, item: &Item, settings: &Settings) -> Vec<Form> {
    let whole_phrases = item.spans.iter().filter_map(|span| {
        let Source::Part(_) = span.source else {
            return None;
        };
        let text = board.sources.get(span.source)?;
        let all_live = (0..text.len()).all(|word| text.state(word) == Some(WordState::Live));
        let whole = span.words.start == 0 && span.words.end == text.len() && all_live;
        whole.then_some((*span, text))
    });
    let marks = whole_phrases.filter_map(|(span, text)| {
        let language = settings.language(&text.language)?;
        let words: Vec<&str> = text.words.iter().map(Spoken::as_str).collect();
        let rule = language.command(&words.join(" "))?.text_rule()?;
        let written = apply(rule, &words, language)?;
        let free = !item.forms.iter().any(|form| overlaps(form.span, span));
        free.then(|| Form {
            rule,
            span,
            written: Spoken::new(written),
        })
    });
    marks.collect()
}

/// True when `span` lies inside one of `spans`.
fn inside(spans: &[Span], span: Span) -> bool {
    spans.iter().any(|outer| {
        outer.source == span.source
            && outer.words.start <= span.words.start
            && span.words.end <= outer.words.end
    })
}

/// True when two spans share a word.
fn overlaps(one: Span, other: Span) -> bool {
    one.source == other.source
        && one.words.start < other.words.end
        && other.words.start < one.words.end
}
