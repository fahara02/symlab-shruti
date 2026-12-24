//! Settings to start from, and a client that speaks parts in frames.

use shruti_core::*;

/// Samples per frame: 100 ms at 16 kHz.
pub const FRAME: usize = 1600;

/// English with decisive sides, negations and numbers; two recognisers, the second a fallback;
/// a plain field, a second plain field, and a group with two fields that repeat in rows.
pub fn draft() -> SettingsDraft {
    let mut english = LanguageDraft::new("en", &[Script::Latin]);
    english.decisive = ["left", "right", "no", "not"].map(str::to_owned).to_vec();
    english.words = vec!["listed".to_owned()];
    let mut bangla = LanguageDraft::new("bn", &[Script::Bengali]);
    bangla.decisive = vec!["না".to_owned()];
    let mut local = RecogniserDraft::new("local");
    local.fallback = true;
    let mut draft = SettingsDraft::default();
    draft.language = "en".to_owned();
    draft.languages = vec![english, bangla];
    draft.recognisers = vec![RecogniserDraft::new("cloud"), local];
    draft.layout.fields = vec![
        FieldDraft::plain("notes"),
        FieldDraft::plain("summary"),
        FieldDraft {
            id: "rows".to_owned(),
            fields: vec![FieldDraft::plain("name"), FieldDraft::plain("amount")],
            ..FieldDraft::default()
        },
        FieldDraft::alone("side"),
    ];
    draft
}

/// Checked settings from `draft()` changed by `change`.
pub fn settings_with(change: impl FnOnce(&mut SettingsDraft)) -> Settings {
    let mut draft = draft();
    change(&mut draft);
    Settings::check(&draft).expect("test settings are valid")
}

/// A started dictation with `draft()` changed by `change`.
pub fn start_with(change: impl FnOnce(&mut SettingsDraft)) -> (Dictation, Step) {
    Dictation::start(settings_with(change), TimeMs(0))
}

/// A started dictation with the plain settings, live words off.
pub fn start() -> Dictation {
    start_with(|draft| draft.live_words = false).0
}

/// Samples of a tone, never all silence.
pub fn tone(length: usize, seed: i16) -> Vec<i16> {
    (0..length)
        .map(|index| ((index as i16).wrapping_mul(31)).wrapping_add(seed) | 1)
        .collect()
}

/// The frames of a part of `length` samples.
pub fn frames(part: u32, start: u64, length: usize) -> Vec<Frame> {
    let sound = tone(length, part as i16);
    sound
        .chunks(FRAME)
        .enumerate()
        .map(|(index, chunk)| Frame {
            part: PartNo(part),
            part_start: SampleOffset(start),
            offset: Samples((index * FRAME) as u64),
            pcm: chunk.to_vec(),
        })
        .collect()
}

/// Sends a whole part, then its cut; returns every step.
pub fn speak(
    dictation: &mut Dictation,
    at: u64,
    part: u32,
    start: u64,
    length: usize,
) -> Vec<Step> {
    let mut steps: Vec<Step> = frames(part, start, length)
        .into_iter()
        .map(|frame| dictation.step(TimeMs(at), &Command::Sound(frame)))
        .collect();
    let cut = Command::Cut {
        part: PartNo(part),
        part_start: SampleOffset(start),
        length: Samples(length as u64),
        voiced: true,
    };
    steps.push(dictation.step(TimeMs(at), &cut));
    steps
}

/// The hearing wishes in steps.
pub fn hear_wishes(steps: &[Step]) -> Vec<HearWish> {
    steps
        .iter()
        .flat_map(|step| step.wishes.iter())
        .filter_map(|wish| match wish {
            Wish::Hear(hear) => Some(hear.clone()),
            Wish::ReadLive(_) | Wish::Place(_) | Wish::Forget(_) => None,
        })
        .collect()
}

/// The placement wishes in steps.
pub fn place_wishes(steps: &[Step]) -> Vec<PlaceWish> {
    steps
        .iter()
        .flat_map(|step| step.wishes.iter())
        .filter_map(|wish| match wish {
            Wish::Place(place) => Some(place.clone()),
            Wish::Hear(_) | Wish::ReadLive(_) | Wish::Forget(_) => None,
        })
        .collect()
}

/// Answers a wish with heard text.
pub fn heard(dictation: &mut Dictation, at: u64, wish: WishId, text: &str) -> Step {
    let answer = WishAnswer::Heard {
        text: Spoken::new(text.to_owned()),
        confidence: None,
        provisional: false,
    };
    dictation.step(TimeMs(at), &Command::Result { wish, answer })
}

/// Every event kind in steps.
pub fn kinds(steps: &[Step]) -> Vec<EventKind> {
    steps
        .iter()
        .flat_map(|step| step.events.iter().map(|event| event.kind.clone()))
        .collect()
}

/// The phrases among the events of a dictation.
pub fn phrases(dictation: &Dictation) -> Vec<Phrase> {
    dictation
        .events()
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Phrase(phrase) => Some((**phrase).clone()),
            _ => None,
        })
        .collect()
}

/// A proposal that puts every live word of every source, in order, as one item per source into
/// the field `notes`.
pub fn place_everything(board: &Board) -> Proposal {
    place_all(board, false)
}

/// Like `place_everything`, but disputed words of open questions are placed too, as heard: the
/// core must then mark every item that holds or touches them.
pub fn place_everything_with_questions(board: &Board) -> Proposal {
    place_all(board, true)
}

fn place_all(board: &Board, with_questions: bool) -> Proposal {
    let (persons, asked) = held_words(board);
    let mut items = Vec::new();
    for (source, text) in board.sources.iter() {
        if text.persons {
            continue;
        }
        let mut spans = Vec::new();
        let mut run: Option<u32> = None;
        for word in 0..=text.len() {
            let free = word < text.len()
                && text.state(word) == Some(WordState::Live)
                && !persons.contains(&(*source, word))
                && (with_questions || !asked.contains(&(*source, word)));
            match (free, run) {
                (true, None) => run = Some(word),
                (false, Some(start)) => {
                    spans.push(Span {
                        source: *source,
                        words: WordRange { start, end: word },
                    });
                    run = None;
                }
                _ => {}
            }
        }
        if !spans.is_empty() {
            let place = Place::Field {
                field: FieldId("notes".to_owned()),
                row: 0,
            };
            items.push(ProposedItem {
                keep: None,
                place,
                certainty: Certainty::Certain,
                spans,
            });
        }
    }
    Proposal {
        forms: Vec::new(),
        items,
    }
}

/// Words of the person's items and of open questions.
pub fn held_words(
    board: &Board,
) -> (
    std::collections::BTreeSet<(Source, u32)>,
    std::collections::BTreeSet<(Source, u32)>,
) {
    let mut persons = std::collections::BTreeSet::new();
    for item in board
        .items
        .iter()
        .filter(|item| item.owner == Owner::Person)
    {
        for span in &item.spans {
            persons.extend((span.words.start..span.words.end).map(|word| (span.source, word)));
        }
    }
    let mut asked = std::collections::BTreeSet::new();
    for question in board.questions.values() {
        asked.extend(
            (question.words.start..question.words.end)
                .map(|word| (Source::Part(question.part), word)),
        );
    }
    (persons, asked)
}
