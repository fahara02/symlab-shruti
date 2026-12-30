//! Events, items, questions and the board in their gRPC form. Each core type has one function
//! here; every `match` is complete, so a new kind in the core does not compile until it is
//! mapped.

use std::collections::HashMap;

use shruti_core::{
    Board, Certainty, Change, Doubt, Event, EventKind, Focus, Form, Gap, Item, Missing, NotHeard,
    NotHeardReason, Owner, Phrase, Place, PlacementFault, Question, QuestionKind, RecogniserNo,
    Reply, Rule, Settings, Source, Span, Stretch, VoiceCommand, WordRange,
};
use shruti_core::{NotCarriedOut, UnmadeChange};

use super::v1 as wire;
use super::v1::event::Kind;

/// An event.
#[must_use]
pub fn event(event: &Event) -> wire::Event {
    wire::Event {
        seq: event.seq.0,
        at_ms: event.at.0,
        kind: Some(kind(&event.kind)),
    }
}

/// The kind of an event with what it carries.
fn kind(kind: &EventKind) -> Kind {
    match kind {
        EventKind::Started(settings) => Kind::Started(started(settings)),
        EventKind::Rebuilt { epoch } => Kind::Rebuilt(wire::Rebuilt { epoch: epoch.0 }),
        EventKind::Phrase(phrase) => Kind::Phrase(phrase_of(phrase)),
        EventKind::NotHeard(not_heard) => Kind::NotHeard(not_heard_of(not_heard)),
        EventKind::Discarded { part } => Kind::Discarded(wire::Discarded { part: part.0 }),
        EventKind::Missing(missing) => Kind::Missing(missing_of(*missing)),
        EventKind::LanguageSet { from, code } => Kind::LanguageSet(language_set(*from, code)),
        EventKind::FocusSet(focus) => Kind::FocusSet(focus_of(focus)),
        EventKind::Paused | EventKind::Unpaused => small_kind(kind),
        EventKind::Undone { part, kept } => Kind::Undone(undone(*part, kept)),
        EventKind::Edited { items } => Kind::Edited(wire::EditedItems {
            items: item_ids(items),
        }),
        EventKind::Placed(placement) => Kind::Placed(placement_of(placement)),
        EventKind::Asked(question) => Kind::Asked(question_of(question)),
        EventKind::Answered { question, reply } => Kind::Answered(wire::Answered {
            question: question.0,
            reply: Some(reply_of(reply)),
        }),
        EventKind::Stopping { next_part } => Kind::Stopping(wire::Stopping {
            next_part: next_part.0,
        }),
        EventKind::LeftNotPlaced { why } => Kind::LeftNotPlaced(wire::LeftNotPlaced {
            why: placement_fault(*why).into(),
        }),
        EventKind::Spoken { part, command } => Kind::Spoken(spoken(*part, *command)),
        EventKind::Corrected { target, with } => Kind::Corrected(corrected(target, with)),
        EventKind::NotCarriedOut(change) => Kind::NotCarriedOut(not_carried_out(change)),
        EventKind::LateText { part, text } => Kind::LateText(late_text(*part, text)),
        EventKind::PlaceAsked | EventKind::FieldAdded(_) => small_kind(kind),
        EventKind::Finished { phrases, revision } => Kind::Finished(wire::Finished {
            phrases: *phrases,
            revision: revision.0,
        }),
    }
}

/// A phrase taken out, with the person's items that keep its words.
fn undone(part: shruti_core::PartNo, kept: &[shruti_core::ItemId]) -> wire::Undone {
    wire::Undone {
        part: part.0,
        kept: item_ids(kept),
    }
}

/// A phrase that was a spoken command.
fn spoken(part: shruti_core::PartNo, command: VoiceCommand) -> wire::Spoken {
    wire::Spoken {
        part: part.0,
        command: voice_command(command).into(),
    }
}

/// The text of a part not heard, come later.
fn late_text(part: shruti_core::PartNo, text: &shruti_core::Spoken) -> wire::LateText {
    wire::LateText {
        part: part.0,
        text: text.as_str().to_owned(),
    }
}

/// A spoken change not carried out, with why.
fn not_carried_out(change: &UnmadeChange) -> wire::NotCarriedOut {
    use wire::NotCarriedOutReason as Why;
    let mut out = wire::NotCarriedOut {
        part: change.part.0,
        command: voice_command(change.command).into(),
        ..wire::NotCarriedOut::default()
    };
    let reason = match &change.reason {
        NotCarriedOut::TargetUnknown { missing_part } => {
            out.missing_part = Some(missing_part.0);
            Why::TargetUnknown
        }
        NotCarriedOut::NoTarget => Why::NoTarget,
        NotCarriedOut::SeveralTargets => Why::SeveralTargets,
        NotCarriedOut::AlreadyThatValue => Why::AlreadyThatValue,
        NotCarriedOut::HiddenInLongerWord { word } => {
            word.as_str().clone_into(&mut out.word);
            Why::HiddenInLongerWord
        }
        NotCarriedOut::BelongsToPerson { item } => {
            out.item = item.map(|item| item.0);
            Why::BelongsToPerson
        }
        NotCarriedOut::WaitsOnQuestion { question } => {
            out.question = Some(question.0);
            Why::WaitsOnQuestion
        }
    };
    out.reason = reason.into();
    out
}

/// The kinds that carry little: a pause, an unpause, a new placement asked for by the host, a
/// field added to the layout.
fn small_kind(kind: &EventKind) -> Kind {
    if let EventKind::FieldAdded(field) = kind {
        return Kind::FieldAdded(wire::FieldAdded {
            id: field.id.clone(),
            fields: field.fields.iter().map(|inner| inner.id.clone()).collect(),
        });
    }
    if matches!(kind, EventKind::Paused) {
        return Kind::Paused(wire::Paused {});
    }
    if matches!(kind, EventKind::Unpaused) {
        return Kind::Unpaused(wire::Unpaused {});
    }
    Kind::PlaceAsked(wire::PlaceAsked {})
}

/// A spoken correction.
fn corrected(target: &Span, with: &Span) -> wire::Corrected {
    wire::Corrected {
        target: Some(span(target)),
        with: Some(span(with)),
    }
}

/// Parts from `from` on are heard in another language.
fn language_set(from: shruti_core::PartNo, code: &str) -> wire::LanguageSet {
    wire::LanguageSet {
        from: from.0,
        code: code.to_owned(),
    }
}

/// Item ids as numbers.
fn item_ids(items: &[shruti_core::ItemId]) -> Vec<u64> {
    items.iter().map(|item| item.0).collect()
}

/// What changed on the page.
fn placement_of(placement: &shruti_core::Placement) -> wire::Placement {
    wire::Placement {
        revision: placement.revision.0,
        changes: placement.changes.iter().map(change).collect(),
    }
}

/// The settings a dictation started with, as far as a client reads them.
#[must_use]
pub fn started(settings: &Settings) -> wire::Started {
    let recognisers = (0..=u16::MAX)
        .map_while(|number| settings.recogniser(RecogniserNo(number)))
        .map(|recogniser| wire::RecogniserInfo {
            name: recogniser.name().to_owned(),
            languages: recogniser.language_codes().to_vec(),
            answer_budget_ms: recogniser.answer_budget().0,
            fallback: recogniser.is_fallback(),
            shortest_ms: recogniser.shortest().0,
        });
    let limits = shruti_json::settings::limits_json(settings.limits());
    let limits: HashMap<String, u64> = limits
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| value.as_u64().map(|value| (name.clone(), value)))
        .collect();
    wire::Started {
        sample_rate_hz: settings.sample_rate().0,
        keeps_sound: settings.keeps_sound(),
        language: settings.starting_language().to_owned(),
        recognisers: recognisers.collect(),
        field_count: u32::try_from(settings.layout().len()).unwrap_or(u32::MAX),
        limits,
        second_hearing: settings.second_hearing(),
        live_words: settings.live_words(),
        placement: settings.placement(),
        low_confidence_permille: u32::from(settings.low_confidence().get()),
        third_hearing: settings.third_hearing(),
        switch_language_by_script: settings.switch_language_by_script(),
    }
}

/// A phrase.
fn phrase_of(phrase: &Phrase) -> wire::Phrase {
    wire::Phrase {
        part: phrase.part.0,
        start: phrase.start.0,
        length: phrase.length.0,
        text: phrase.text.as_str().to_owned(),
        language: phrase.language.clone(),
        recogniser: u32::from(phrase.recogniser.0),
        confidence: phrase
            .confidence
            .map(|confidence| u32::from(confidence.get())),
        doubt: Some(doubt_of(phrase.doubt)),
        gaps: phrase.gaps.iter().map(gap).collect(),
        times: phrase.times.iter().map(stretch).collect(),
        from_unvoiced: phrase.from_unvoiced,
    }
}

/// What keeps a phrase from being settled.
const fn doubt_of(doubt: Doubt) -> wire::Doubt {
    wire::Doubt {
        provisional: doubt.provisional,
        low_confidence: doubt.low_confidence,
        unchecked: doubt.unchecked,
        disputed: doubt.disputed,
        unasked: doubt.unasked,
    }
}

/// Missing sound.
const fn gap(gap: &Gap) -> wire::Stretch {
    wire::Stretch {
        from: gap.from.0,
        to: gap.to.0,
    }
}

/// A stretch of sound.
const fn stretch(stretch: &Stretch) -> wire::Stretch {
    wire::Stretch {
        from: stretch.from.0,
        to: stretch.to.0,
    }
}

/// A part that could not be heard.
fn not_heard_of(not_heard: &NotHeard) -> wire::NotHeard {
    let reason = match not_heard.reason {
        NotHeardReason::NoRecogniser => wire::NotHeardReason::NoRecogniser,
        NotHeardReason::AllFailed => wire::NotHeardReason::AllFailed,
        NotHeardReason::TooManyGaps => wire::NotHeardReason::TooManyGaps,
        NotHeardReason::TooShort => wire::NotHeardReason::TooShort,
        NotHeardReason::EmptyAnswer => wire::NotHeardReason::EmptyAnswer,
        NotHeardReason::Unvoiced => wire::NotHeardReason::Unvoiced,
    };
    wire::NotHeard {
        part: not_heard.part.0,
        start: not_heard.start.0,
        length: not_heard.length.0,
        reason: reason.into(),
        gaps: not_heard.gaps.iter().map(gap).collect(),
    }
}

/// Parts that never arrived.
fn missing_of(missing: Missing) -> wire::Missing {
    wire::Missing {
        part: missing.part.0,
        last: missing.last.0,
        from: missing.from.0,
        to: missing.to.map(|to| to.0),
    }
}

/// The person's cursor.
#[must_use]
pub fn focus_of(focus: &Focus) -> wire::Focus {
    wire::Focus {
        field: focus.field.as_ref().map(|field| field.0.clone()),
        row: focus.row,
        only: focus.only,
    }
}

/// One change on the page.
fn change(change: &Change) -> wire::Change {
    let kind = match change {
        Change::Added(item) => wire::change::Kind::Added(item_of(item)),
        Change::Replaced(item) => wire::change::Kind::Replaced(item_of(item)),
        Change::Removed(id) => wire::change::Kind::Removed(id.0),
    };
    wire::Change { kind: Some(kind) }
}

/// An item.
fn item_of(item: &Item) -> wire::Item {
    let owner = match item.owner {
        Owner::Engine => wire::Owner::Engine,
        Owner::Person => wire::Owner::Person,
    };
    let certainty = match item.certainty {
        Certainty::Certain => wire::Certainty::Certain,
        Certainty::ToConfirm => wire::Certainty::ToConfirm,
    };
    wire::Item {
        id: item.id.0,
        owner: owner.into(),
        place: Some(place_of(&item.place)),
        certainty: certainty.into(),
        spans: item.spans.iter().map(span).collect(),
        text: item.text.as_str().to_owned(),
        disputes: item.disputes.iter().map(|question| question.0).collect(),
        forms: item.forms.iter().map(form).collect(),
    }
}

/// Where an item stands.
fn place_of(place: &Place) -> wire::Place {
    let kind = match place {
        Place::Field { field, row } => wire::place::Kind::Field(wire::FieldPlace {
            field: field.0.clone(),
            row: *row,
        }),
        Place::NotPlaced => wire::place::Kind::NotPlaced(wire::NotPlaced {}),
        Place::Instruction => wire::place::Kind::Instruction(wire::Instruction {}),
    };
    wire::Place { kind: Some(kind) }
}

/// Words of a source.
pub(super) fn span(span: &Span) -> wire::Span {
    wire::Span {
        source: Some(source(span.source)),
        words: Some(words(span.words)),
    }
}

/// A phrase or an amendment.
const fn source(source: Source) -> wire::Source {
    let kind = match source {
        Source::Part(part) => wire::source::Kind::Part(part.0),
        Source::Amendment(amendment) => wire::source::Kind::Amendment(amendment.0),
    };
    wire::Source { kind: Some(kind) }
}

/// A range of words.
const fn words(range: WordRange) -> wire::WordRange {
    wire::WordRange {
        start: range.start,
        end: range.end,
    }
}

/// Words written by a rule.
fn form(form: &Form) -> wire::FormWritten {
    let rule = match form.rule {
        Rule::Number => wire::Rule::Number,
        Rule::Unit => wire::Rule::Unit,
        Rule::NewLine => wire::Rule::NewLine,
        Rule::NewParagraph => wire::Rule::NewParagraph,
        Rule::FullStop => wire::Rule::FullStop,
    };
    wire::FormWritten {
        rule: rule.into(),
        span: Some(span(&form.span)),
        written: form.written.as_str().to_owned(),
    }
}

/// A question for the person.
fn question_of(question: &Question) -> wire::Question {
    let kind = match question.kind {
        QuestionKind::HeardDifferently => wire::QuestionKind::HeardDifferently,
        QuestionKind::HeardOnce => wire::QuestionKind::HeardOnce,
        QuestionKind::NearHeading => wire::QuestionKind::NearHeading,
    };
    wire::Question {
        id: question.id.0,
        kind: kind.into(),
        part: question.part.0,
        words: Some(words(question.words)),
        options: question
            .options
            .iter()
            .map(|option| option.as_str().to_owned())
            .collect(),
        recommended: question.recommended,
        text: question.text().to_owned(),
    }
}

/// The person's reply.
#[must_use]
pub fn reply_of(reply: &Reply) -> wire::Reply {
    let kind = match reply {
        Reply::Choose(option) => wire::reply::Kind::Choose(*option),
        Reply::Typed(text) => wire::reply::Kind::Typed(text.as_str().to_owned()),
        Reply::Dismiss => wire::reply::Kind::Dismiss(wire::Dismiss {}),
    };
    wire::Reply { kind: Some(kind) }
}

/// Why a placement was refused.
#[must_use]
pub const fn placement_fault(why: PlacementFault) -> wire::PlacementFault {
    match why {
        PlacementFault::Stale => wire::PlacementFault::Stale,
        PlacementFault::UnknownField => wire::PlacementFault::UnknownField,
        PlacementFault::BadRow => wire::PlacementFault::BadRow,
        PlacementFault::EmptySpan => wire::PlacementFault::EmptySpan,
        PlacementFault::SpanOutOfRange => wire::PlacementFault::SpanOutOfRange,
        PlacementFault::SourceGone => wire::PlacementFault::SourceGone,
        PlacementFault::WordTwice => wire::PlacementFault::WordTwice,
        PlacementFault::SplitsDecisive => wire::PlacementFault::SplitsDecisive,
        PlacementFault::PersonsWords => wire::PlacementFault::PersonsWords,
        PlacementFault::UnknownItem => wire::PlacementFault::UnknownItem,
        PlacementFault::PersonsItem => wire::PlacementFault::PersonsItem,
        PlacementFault::KeptTwice => wire::PlacementFault::KeptTwice,
        PlacementFault::TooMany => wire::PlacementFault::TooMany,
        PlacementFault::FormOutsideItem => wire::PlacementFault::FormOutsideItem,
        PlacementFault::RuleDoesNotApply => wire::PlacementFault::RuleDoesNotApply,
    }
}

/// A spoken command.
const fn voice_command(command: VoiceCommand) -> wire::VoiceCommand {
    match command {
        VoiceCommand::UndoLast => wire::VoiceCommand::UndoLast,
        VoiceCommand::CorrectLast => wire::VoiceCommand::CorrectLast,
        VoiceCommand::Change => wire::VoiceCommand::Change,
        VoiceCommand::NextRow => wire::VoiceCommand::NextRow,
        VoiceCommand::GoTo => wire::VoiceCommand::GoTo,
        VoiceCommand::NewLine => wire::VoiceCommand::NewLine,
        VoiceCommand::NewParagraph => wire::VoiceCommand::NewParagraph,
        VoiceCommand::FullStop => wire::VoiceCommand::FullStop,
        VoiceCommand::StopDictation => wire::VoiceCommand::StopDictation,
        VoiceCommand::NextField => wire::VoiceCommand::NextField,
        VoiceCommand::PreviousField => wire::VoiceCommand::PreviousField,
    }
}

/// The board of a snapshot, with the cursor and the number of its last event.
#[must_use]
pub fn snapshot(board: &Board, focus: &Focus, latest: u64) -> wire::Snapshot {
    let reading = board.reading().into_iter().map(|(source_of, word)| {
        let range = WordRange {
            start: word,
            end: word.saturating_add(1),
        };
        let one = Span {
            source: source_of,
            words: range,
        };
        wire::ReadingWord {
            source: Some(source(source_of)),
            word,
            text: board.sources.text_of(&[one]).unwrap_or_default(),
        }
    });
    wire::Snapshot {
        items: board.items.iter().map(item_of).collect(),
        questions: board.questions.values().map(question_of).collect(),
        reading: reading.collect(),
        focus: Some(focus_of(focus)),
        latest_seq: latest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shruti_core::{FieldId, ItemId, PartNo, QuestionId, Revision, Seq, Spoken, TimeMs};

    fn item(place: Place) -> Item {
        Item {
            id: ItemId(4),
            owner: Owner::Person,
            place,
            certainty: Certainty::ToConfirm,
            spans: vec![Span {
                source: Source::Part(PartNo(2)),
                words: WordRange { start: 0, end: 3 },
            }],
            text: Spoken::new("valve two closed".to_owned()),
            disputes: vec![QuestionId(1)],
            forms: Vec::new(),
        }
    }

    // covers: REQ-SERVE-008
    #[test]
    fn every_place_maps_the_instruction_too() {
        let instruction = item_of(&item(Place::Instruction));
        assert_eq!(
            instruction.place.unwrap().kind,
            Some(wire::place::Kind::Instruction(wire::Instruction {}))
        );
        let field = Place::Field {
            field: FieldId("notes".to_owned()),
            row: 2,
        };
        let placed = item_of(&item(field));
        assert_eq!(
            placed.place.unwrap().kind,
            Some(wire::place::Kind::Field(wire::FieldPlace {
                field: "notes".to_owned(),
                row: 2
            }))
        );
        assert_eq!(placed.owner, i32::from(wire::Owner::Person));
        assert_eq!(placed.text, "valve two closed");
        assert_eq!(placed.disputes, vec![1]);
    }

    // covers: REQ-SERVE-008
    #[test]
    fn a_placement_event_keeps_its_number_moment_and_changes() {
        let placement = shruti_core::Placement {
            revision: Revision(3),
            changes: vec![
                Change::Added(item(Place::NotPlaced)),
                Change::Removed(ItemId(9)),
            ],
        };
        let happened = Event {
            seq: Seq(7),
            at: TimeMs(1_500),
            kind: EventKind::Placed(placement),
        };
        let mapped = event(&happened);
        assert_eq!((mapped.seq, mapped.at_ms), (7, 1_500));
        let Some(Kind::Placed(placed)) = mapped.kind else {
            panic!("a placement");
        };
        assert_eq!(placed.revision, 3);
        assert_eq!(placed.changes.len(), 2);
        assert_eq!(placed.changes[1].kind, Some(wire::change::Kind::Removed(9)));
    }
}
