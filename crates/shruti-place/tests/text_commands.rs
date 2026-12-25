//! The rule placer and text commands: "new line" and "full stop" go with the sentence before
//! them, so the mark stands in that item's text.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    missing_docs,
    unused_results
)]
#![allow(clippy::wildcard_enum_match_arm)]

use shruti_core::*;
use shruti_place::*;

const SECOND: usize = 16_000;

fn settings(second_hearing: bool) -> Settings {
    let mut english = LanguageDraft::new("en", &[Script::Latin]);
    english.decisive = ["left", "right", "no", "not"].map(str::to_owned).to_vec();
    english.commands = vec![
        ("new line".to_owned(), VoiceCommand::NewLine),
        ("full stop".to_owned(), VoiceCommand::FullStop),
    ];
    let named = |id: &str, name: &str| FieldDraft {
        names: vec![("en".to_owned(), name.to_owned())],
        ..FieldDraft::plain(id)
    };
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![english],
        recognisers: vec![RecogniserDraft::new("cloud"), RecogniserDraft::new("local")],
        layout: LayoutDraft {
            fields: vec![named("notes", "Notes"), named("summary", "Summary")],
        },
        live_words: false,
        second_hearing,
        ..SettingsDraft::default()
    };
    Settings::check(&draft).unwrap()
}

fn placer(settings: &Settings) -> RulePlacer {
    let field = |id: &str, title: &str| FieldDescription {
        id: id.to_owned(),
        title: title.to_owned(),
        ..FieldDescription::default()
    };
    let draft = DescriptionDraft {
        fields: vec![field("notes", "Notes"), field("summary", "Summary")],
    };
    RulePlacer::new(Description::check(&draft, settings).unwrap())
}

/// A dictation, the rule placer, and the placement wish awaited.
struct Run {
    dictation: Dictation,
    placer: RulePlacer,
    place: Option<WishId>,
    now: u64,
}

impl Run {
    fn new(second_hearing: bool) -> Run {
        let settings = settings(second_hearing);
        let placer = placer(&settings);
        let (dictation, _) = Dictation::start(settings, TimeMs(0));
        Run {
            dictation,
            placer,
            place: None,
            now: 0,
        }
    }

    fn step(&mut self, command: &Command) -> Step {
        self.now += 10;
        let step = self.dictation.step(TimeMs(self.now), command);
        for wish in &step.wishes {
            if let Wish::Place(place) = wish {
                self.place = Some(place.id);
            }
        }
        step
    }

    /// One part: the first recogniser hears `first`, the second (when asked) `second`.
    fn say(&mut self, part: u32, first: &str, second: &str) {
        let start = SampleOffset(u64::from(part) * 100_000);
        let frame = Frame {
            part: PartNo(part),
            part_start: start,
            offset: Samples(0),
            pcm: vec![1_i16; SECOND],
        };
        self.step(&Command::Sound(frame));
        let cut = Command::Cut {
            part: PartNo(part),
            part_start: start,
            length: Samples(SECOND as u64),
            voiced: true,
        };
        let step = self.step(&cut);
        for wish in step.wishes {
            let Wish::Hear(hear) = wish else { continue };
            let text = if hear.recogniser == RecogniserNo(0) {
                first
            } else {
                second
            };
            let answer = WishAnswer::Heard {
                text: Spoken::new(text.to_owned()),
                confidence: None,
                provisional: false,
            };
            self.step(&Command::Result {
                wish: hear.id,
                answer,
            });
        }
    }

    /// Answers every placement wish with the rule placer's proposal, until none is awaited.
    fn place_all(&mut self) {
        for _ in 0..4 {
            let Some(wish) = self.place.take() else {
                return;
            };
            let proposal = self.placer.propose(&self.dictation);
            let answer = WishAnswer::Placed(proposal);
            let step = self.step(&Command::Result { wish, answer });
            let refused = step.failures.iter().any(|failure| {
                let Failure::PlacementRefused { why } = failure else {
                    return false;
                };
                *why != PlacementFault::Stale
            });
            assert!(!refused, "{:?}", step.failures);
        }
    }

    /// Every item: where it stands, its text, and whether it is shown to confirm.
    fn items(&self) -> Vec<(String, String, bool)> {
        let items = self.dictation.board().items.iter();
        let shown = items.map(|item| {
            let place = match &item.place {
                Place::Field { field, .. } => field.0.clone(),
                Place::NotPlaced => "not placed".to_owned(),
                Place::Instruction => "instruction".to_owned(),
            };
            let to_confirm = item.certainty == Certainty::ToConfirm;
            (place, item.text.as_str().to_owned(), to_confirm)
        });
        shown.collect()
    }
}

fn shown(place: &str, text: &str, to_confirm: bool) -> (String, String, bool) {
    (place.to_owned(), text.to_owned(), to_confirm)
}

// covers: REQ-VOICE-009
#[test]
fn a_text_command_stays_with_the_sentence_before_it() {
    let mut run = Run::new(false);
    let texts = [
        "the window is cracked",
        "full stop",
        "new line",
        "replace the pane",
    ];
    for (part, text) in texts.iter().enumerate() {
        run.say(part as u32, text, text);
    }
    run.place_all();
    assert_eq!(
        run.items(),
        [shown(
            "not placed",
            "the window is cracked.\nreplace the pane",
            true
        )]
    );
    let summary = ["Summary.", "the pane", "full stop"];
    let mut run = Run::new(false);
    for (part, text) in summary.iter().enumerate() {
        run.say(part as u32, text, text);
    }
    run.place_all();
    assert_eq!(
        run.items(),
        [
            shown("instruction", "Summary.", false),
            shown("summary", "the pane.", false)
        ]
    );
}
