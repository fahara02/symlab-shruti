//! A whole dictation in one screen: settings, one spoken part, its hearing, its placement, and
//! the end. The host's recogniser and placer are played by `world`.

use std::io::Write;

use shruti_core::{
    Answer, Certainty, Command, Dictation, FieldDraft, FieldId, Frame, LanguageDraft, LayoutDraft,
    PartNo, Place, Proposal, ProposedItem, RecogniserDraft, SampleOffset, Samples, Script,
    Settings, SettingsDraft, Source, Span, Spoken, TimeMs, Wish, WishAnswer, WishId, WordRange,
};

type Failed = Box<dyn std::error::Error>;

/// English, one recogniser, one field.
fn settings() -> Result<Settings, Failed> {
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![LanguageDraft::new("en", &[Script::Latin])],
        recognisers: vec![RecogniserDraft::new("my recogniser")],
        layout: LayoutDraft {
            fields: vec![FieldDraft::plain("notes")],
        },
        live_words: false,
        ..SettingsDraft::default()
    };
    Settings::check(&draft).map_err(|problems| format!("{problems:?}").into())
}

/// Sends one second of sound as part 0 and cuts it; returns the wishes that follow.
fn speak(dictation: &mut Dictation) -> Result<Vec<Wish>, Failed> {
    let (part, part_start) = (PartNo(0), SampleOffset(0));
    let pcm = vec![1; 16_000];
    let frame = Frame {
        part,
        part_start,
        offset: Samples(0),
        pcm,
    };
    let taken = dictation.step(TimeMs(1_000), &Command::Sound(frame)).answer;
    if taken != Answer::Taken {
        return Err(format!("frame not taken: {taken:?}").into());
    }
    let cut = Command::Cut {
        part,
        part_start,
        length: Samples(16_000),
        voiced: true,
    };
    Ok(dictation.step(TimeMs(1_000), &cut).wishes)
}

/// The host's side: a recogniser that hears three words, a placer that puts them in "notes".
fn world(wish: Wish) -> Option<(WishId, WishAnswer)> {
    match wish {
        Wish::Hear(hear) => {
            let text = Spoken::new("no water seen".to_owned());
            Some((
                hear.id,
                WishAnswer::Heard {
                    text,
                    confidence: None,
                    provisional: false,
                },
            ))
        }
        Wish::Place(place) => {
            let words = WordRange { start: 0, end: 3 };
            let spans = vec![Span {
                source: Source::Part(PartNo(0)),
                words,
            }];
            let field = Place::Field {
                field: FieldId("notes".to_owned()),
                row: 0,
            };
            let item = ProposedItem {
                keep: None,
                place: field,
                certainty: Certainty::Certain,
                spans,
            };
            Some((
                place.id,
                WishAnswer::Placed(Proposal {
                    forms: Vec::new(),
                    items: vec![item],
                }),
            ))
        }
        Wish::ReadLive(_) | Wish::Forget(_) => None,
    }
}

fn main() -> Result<(), Failed> {
    let (mut dictation, _) = Dictation::start(settings()?, TimeMs(0));
    let mut wishes = speak(&mut dictation)?;
    let mut at: u64 = 1_000;
    while let Some(wish) = wishes.pop() {
        let Some((wish, answer)) = world(wish) else {
            continue;
        };
        at = at.saturating_add(300);
        wishes.extend(
            dictation
                .step(TimeMs(at), &Command::Result { wish, answer })
                .wishes,
        );
    }
    let stopped = dictation
        .step(
            TimeMs(at),
            &Command::Stop {
                next_part: PartNo(1),
            },
        )
        .answer;
    if stopped != Answer::Taken {
        return Err(format!("stop not taken: {stopped:?}").into());
    }
    let mut out = std::io::stdout().lock();
    for item in dictation.board().items.iter() {
        writeln!(out, "{:?} holds {:?}", item.place, item.text.as_str())?;
    }
    writeln!(out, "finished: {}", dictation.is_finished())?;
    Ok(())
}
