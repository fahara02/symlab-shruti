//! Applying the forms a placer asks for. Each must lie inside one of its item's spans, overlap no
//! other form of the item, and be a rule that applies to its words in their language; then the
//! core writes what the rule writes. A form that fails any of this refuses the whole placement.
//!
//! A phrase that is, as a whole, a text command of its language ("new line", "full stop") gets
//! its form by the core itself in the item that holds all of its words: the words stay, as heard,
//! and the text shows the mark, with the words as its source.

use crate::base::spoken::Spoken;
use crate::base::units::DurationMs;
use crate::model::answer::Proposal;
use crate::model::defaults::COMMAND_PAUSE_MS;
use crate::model::form::{Form, ProposedForm, Rule, VoiceCommand};
use crate::model::item::Item;
use crate::model::language::Language;
use crate::model::outcome::PlacementFault;
use crate::model::settings::Settings;
use crate::model::words::{Source, Span, WordRange};
use crate::placement::board::Board;
use crate::placement::rules::apply;
use crate::placement::sources::{SourceText, WordState};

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

/// The forms of the text commands an item holds, live and not yet under a form: a phrase that is
/// one as a whole, or one at the end of a phrase where the language switches it on there.
fn text_marks(board: &Board, item: &Item, settings: &Settings) -> Vec<Form> {
    let marks = item.spans.iter().filter_map(|outer| {
        let Source::Part(_) = outer.source else {
            return None;
        };
        let text = board.sources.get(outer.source)?;
        let language = settings.language(&text.language)?;
        let words: Vec<&str> = text.words.iter().map(Spoken::as_str).collect();
        let (rule, range) = mark_range(language, &words, text, settings)?;
        let inside = outer.words.start <= range.start && range.end <= outer.words.end;
        let live = (range.start..range.end).all(|word| text.state(word) == Some(WordState::Live));
        let span = Span {
            source: outer.source,
            words: range,
        };
        let free = !item.forms.iter().any(|form| overlaps(form.span, span));
        let said = words.get(usize::try_from(range.start).ok()?..)?;
        let written = apply(rule, said, language)?;
        (inside && live && free).then(|| Form {
            rule,
            span,
            written: Spoken::new(written),
        })
    });
    marks.collect()
}

/// Letters after which a text command at the end of a phrase stands apart from the words before
/// it: a sentence end, or a comma ("Left window cracked, new line.").
const APART: [char; 13] = [
    '.', '!', '?', ';', ':', ',', '\u{0964}', '\u{0965}', '\u{3002}', '\u{061F}', '\u{2026}',
    '\u{060C}', '\u{3001}',
];

/// The rule and words of the text command in a phrase: the whole phrase, or its end where the
/// language switches the command on there and it stands apart, or after a pause in the word
/// times.
fn mark_range(
    language: &Language,
    words: &[&str],
    text: &SourceText,
    settings: &Settings,
) -> Option<(Rule, WordRange)> {
    let end = text.len();
    if let Some(rule) = language
        .command(&words.join(" "))
        .and_then(VoiceCommand::text_rule)
    {
        return Some((rule, WordRange { start: 0, end }));
    }
    let (command, start) = language.trailing_command(words)?;
    let rule = command.text_rule()?;
    let before = start.checked_sub(1)?;
    let word = words
        .get(before)?
        .trim_end_matches(['"', '\'', ')', '\u{201D}', '\u{2019}']);
    let apart = word.ends_with(APART);
    let pause = settings
        .sample_rate()
        .samples_in(DurationMs(COMMAND_PAUSE_MS.default));
    let paused = match (text.times.get(before), text.times.get(start)) {
        (Some(one), Some(next)) => next.from.0.saturating_sub(one.to.0) >= pause.0,
        (Some(_) | None, _) => false,
    };
    let start = u32::try_from(start).ok()?;
    (apart || paused).then_some((rule, WordRange { start, end }))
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
