//! Dictations for the tests: a layout with comments, an conclusion and a side, a description of
//! those fields, a dictation that has heard some parts, and a way to hand it a proposal.

use shruti_core::*;
use shruti_place::{Description, DescriptionDraft, FieldDescription};

const SECOND: usize = 16_000;

/// The time the core still gives a placement wish, in the tests.
pub const LEFT: DurationMs = DurationMs(12_000);

pub fn settings() -> Settings {
    let mut english = LanguageDraft::new("en", &[Script::Latin]);
    english.decisive = ["left", "right", "no", "not"].map(str::to_owned).to_vec();
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![english],
        recognisers: vec![RecogniserDraft::new("cloud")],
        layout: LayoutDraft {
            fields: vec![
                FieldDraft::plain("comments"),
                FieldDraft::plain("conclusion"),
                FieldDraft::alone("side"),
            ],
        },
        live_words: false,
        ..SettingsDraft::default()
    };
    Settings::check(&draft).unwrap()
}

pub fn description(settings: &Settings) -> Description {
    let field = |id: &str, other: &[&str], terms: &[&str]| FieldDescription {
        id: id.to_owned(),
        title: id.to_owned(),
        other_names: other.iter().map(|name| (*name).to_owned()).collect(),
        terms: terms.iter().map(|term| (*term).to_owned()).collect(),
    };
    let draft = DescriptionDraft {
        fields: vec![
            field("comments", &["what we see"], &["water", "dust"]),
            field("conclusion", &[], &["likely", "in summary"]),
            field("side", &[], &["left", "right"]),
        ],
    };
    Description::check(&draft, settings).unwrap()
}

/// A dictation that has heard `texts`, one part each, and its last placement wish.
pub fn heard(texts: &[&str]) -> (Dictation, Option<PlaceWish>) {
    let (mut dictation, _) = Dictation::start(settings(), TimeMs(0));
    let mut place = None;
    for (number, text) in texts.iter().enumerate() {
        let part = PartNo(number as u32);
        let start = SampleOffset(number as u64 * 100_000);
        let at = TimeMs(number as u64 * 1_000);
        let frame = Frame {
            part,
            part_start: start,
            offset: Samples(0),
            pcm: vec![1_i16; SECOND],
        };
        dictation.step(at, &Command::Sound(frame));
        let cut = Command::Cut {
            part,
            part_start: start,
            length: Samples(SECOND as u64),
            voiced: true,
        };
        let step = dictation.step(at, &cut);
        for wish in step.wishes {
            if let Wish::Hear(hear) = wish {
                let answer = WishAnswer::Heard {
                    text: Spoken::new((*text).to_owned()),
                    confidence: None,
                    provisional: false,
                };
                let command = Command::Result {
                    wish: hear.id,
                    answer,
                };
                let result = dictation.step(at, &command);
                place = place_wish(&result).or(place);
            }
        }
    }
    (dictation, place)
}

fn place_wish(step: &Step) -> Option<PlaceWish> {
    step.wishes.iter().find_map(|wish| match wish {
        Wish::Place(place) => Some(place.clone()),
        _ => None,
    })
}

/// Hands the core a proposal; the placement refusals of the step.
pub fn propose(dictation: &mut Dictation, wish: &PlaceWish, proposal: Proposal) -> Vec<Failure> {
    let command = Command::Result {
        wish: wish.id,
        answer: WishAnswer::Placed(proposal),
    };
    let step = dictation.step(TimeMs(60_000), &command);
    step.failures
        .into_iter()
        .filter(|failure| matches!(failure, Failure::PlacementRefused { .. }))
        .collect()
}

/// Every item as (field, text), sorted.
pub fn texts_by_field(dictation: &Dictation) -> Vec<(String, String)> {
    let mut texts: Vec<(String, String)> = dictation
        .board()
        .items
        .iter()
        .map(|item| (field_of(&item.place), item.text.as_str().to_owned()))
        .collect();
    texts.sort();
    texts
}

/// How sure the core is of the item in `field`.
pub fn certainty_in(dictation: &Dictation, field: &str) -> Option<Certainty> {
    dictation
        .board()
        .items
        .iter()
        .find(|item| field_of(&item.place) == field)
        .map(|item| item.certainty)
}

fn field_of(place: &Place) -> String {
    match place {
        Place::Field { field, .. } => field.0.clone(),
        Place::NotPlaced => "not placed".to_owned(),
        Place::Instruction => "instruction".to_owned(),
    }
}

/// `(field, text)` pairs, sorted, for comparing with [`texts_by_field`].
pub fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = list
        .iter()
        .map(|(field, text)| ((*field).to_owned(), (*text).to_owned()))
        .collect();
    pairs.sort();
    pairs
}
