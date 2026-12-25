//! More spoken commands: new line, new paragraph and full stop become marks in the text of the
//! item that holds their words, with those words as the source (never a word nobody said); stop
//! dictation, next field and previous field are events the host acts on. Several phrases may
//! name one command, and a phrase is compared with its combining marks as letters, with or
//! without a closing full stop or danda.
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
#![allow(
    clippy::wildcard_enum_match_arm,
    clippy::too_many_lines,
    clippy::cognitive_complexity
)]

#[path = "../support/mod.rs"]
mod support;

use shruti_core::*;
use support::checks::Observer;
use support::setup::*;

const LENGTH: usize = 16_000;

fn commands() -> Vec<(String, VoiceCommand)> {
    [
        ("new line", VoiceCommand::NewLine),
        ("next line", VoiceCommand::NewLine),
        ("new paragraph", VoiceCommand::NewParagraph),
        ("full stop", VoiceCommand::FullStop),
        ("period", VoiceCommand::FullStop),
        ("stop dictation", VoiceCommand::StopDictation),
        ("next field", VoiceCommand::NextField),
        ("previous field", VoiceCommand::PreviousField),
    ]
    .into_iter()
    .map(|(phrase, command)| (phrase.to_owned(), command))
    .collect()
}

struct Run {
    dictation: Dictation,
    now: u64,
    part: u32,
    observer: Observer,
    place: Option<PlaceWish>,
}

impl Run {
    fn new(change: impl FnOnce(&mut SettingsDraft)) -> Run {
        let (dictation, step) = start_with(|draft| {
            draft.live_words = false;
            draft.languages[0].commands = commands();
            draft.languages[1].commands = vec![("মুছে দাও".to_owned(), VoiceCommand::UndoLast)];
            change(draft);
        });
        let mut observer = Observer::new("more commands".to_owned());
        observer.see(&dictation, &step, true);
        Run {
            dictation,
            now: 0,
            part: 0,
            observer,
            place: place_wishes(std::slice::from_ref(&step)).pop(),
        }
    }

    fn step(&mut self, command: &Command) -> Step {
        self.now += 10;
        let step = self.dictation.step(TimeMs(self.now), command);
        self.observer.see(&self.dictation, &step, true);
        if let Some(wish) = place_wishes(std::slice::from_ref(&step)).pop() {
            self.place = Some(wish);
        }
        step
    }

    /// Says the next part; returns the step that wrote it.
    fn say(&mut self, text: &str) -> Step {
        let part = self.part;
        self.part += 1;
        let start = u64::from(part) * 100_000;
        let mut steps = Vec::new();
        for frame in frames(part, start, LENGTH) {
            steps.push(self.step(&Command::Sound(frame)));
        }
        steps.push(self.step(&Command::Cut {
            part: PartNo(part),
            part_start: SampleOffset(start),
            length: Samples(LENGTH as u64),
            voiced: true,
        }));
        let wish = hear_wishes(&steps)[0].id;
        let answer = WishAnswer::Heard {
            text: Spoken::new(text.to_owned()),
            confidence: None,
            provisional: false,
        };
        self.step(&Command::Result { wish, answer })
    }

    /// Places every live word, in reading order, as one item in "notes".
    fn place_as_one(&mut self) -> Item {
        for _ in 0..3 {
            let Some(wish) = self.place.take() else {
                break;
            };
            let mut spans: Vec<Span> = Vec::new();
            for (source, word) in self.dictation.board().reading() {
                match spans.last_mut() {
                    Some(last) if last.source == source && last.words.end == word => {
                        last.words.end = word + 1;
                    }
                    _ => spans.push(Span {
                        source,
                        words: WordRange {
                            start: word,
                            end: word + 1,
                        },
                    }),
                }
            }
            let item = ProposedItem {
                keep: None,
                place: Place::Field {
                    field: FieldId("notes".to_owned()),
                    row: 0,
                },
                certainty: Certainty::Certain,
                spans,
            };
            let proposal = Proposal {
                forms: Vec::new(),
                items: vec![item],
            };
            let step = self.step(&Command::Result {
                wish: wish.id,
                answer: WishAnswer::Placed(proposal),
            });
            let refused = step.failures.iter().any(|failure| {
                let Failure::PlacementRefused { why } = failure else {
                    return false;
                };
                *why != PlacementFault::Stale
            });
            assert!(!refused, "{:?}", step.failures);
        }
        self.dictation.board().items.iter().next().cloned().unwrap()
    }

    fn spoken(step: &Step) -> Vec<VoiceCommand> {
        let events = step.events.iter();
        let spoken = events.filter_map(|event| match &event.kind {
            EventKind::Spoken { command, .. } => Some(*command),
            _ => None,
        });
        spoken.collect()
    }

    fn focus(&self) -> Option<String> {
        self.dictation
            .durable()
            .focus
            .field
            .as_ref()
            .map(|f| f.0.clone())
    }
}

// covers: REQ-VOICE-009
#[test]
fn text_commands_are_marks_in_the_item_with_their_words_as_source() {
    let mut run = Run::new(|_| {});
    run.say("the window is cracked");
    run.say("Full stop.");
    run.say("new line");
    run.say("replace the pane");
    run.say("New paragraph.");
    run.say("pump");
    run.say("period");
    let item = run.place_as_one();
    assert_eq!(
        item.text.as_str(),
        "the window is cracked.\nreplace the pane\n\npump."
    );
    let rules: Vec<(Rule, Source)> = item.forms.iter().map(|f| (f.rule, f.span.source)).collect();
    assert_eq!(
        rules,
        [
            (Rule::FullStop, Source::Part(PartNo(1))),
            (Rule::NewLine, Source::Part(PartNo(2))),
            (Rule::NewParagraph, Source::Part(PartNo(4))),
            (Rule::FullStop, Source::Part(PartNo(6))),
        ]
    );
    assert_eq!(item.forms[0].span.words, WordRange { start: 0, end: 2 });
    let tally = run.dictation.tally().unwrap();
    assert_eq!(tally.withdrawn, 0, "the words of a text command stay");
}

// covers: REQ-VOICE-009
#[test]
fn several_phrases_name_one_command_and_inside_a_sentence_they_are_words() {
    let mut run = Run::new(|_| {});
    run.say("the pane");
    run.say("next line");
    run.say("a new line of text");
    let item = run.place_as_one();
    assert_eq!(item.text.as_str(), "the pane\na new line of text");
    assert_eq!(item.forms.len(), 1);
}

// covers: REQ-VOICE-010
#[test]
fn stop_dictation_is_an_event_for_the_host_and_its_words_are_withdrawn() {
    let mut run = Run::new(|_| {});
    run.say("the window is cracked");
    let step = run.say("Stop dictation.");
    assert_eq!(Run::spoken(&step), [VoiceCommand::StopDictation]);
    assert_eq!(run.dictation.durable().phrases, vec![PartNo(0)]);
    assert_eq!(run.dictation.tally().unwrap().withdrawn, 2);
    assert!(!run.dictation.durable().finished, "the host stops it");
}

// covers: REQ-VOICE-010
#[test]
fn next_and_previous_field_move_the_cursor_in_page_order() {
    let mut run = Run::new(|_| {});
    let moves = [
        ("previous field", None, false),
        ("next field", Some("notes"), true),
        ("next field", Some("summary"), true),
        ("next field", Some("name"), true),
        ("previous field", Some("summary"), true),
        ("previous field", Some("notes"), true),
        ("previous field", Some("notes"), false),
    ];
    for (text, field, acts) in moves {
        let step = run.say(text);
        assert_eq!(run.focus().as_deref(), field, "{text}");
        assert_eq!(!Run::spoken(&step).is_empty(), acts, "{text}");
        let moved = step
            .events
            .iter()
            .any(|e| matches!(e.kind, EventKind::FocusSet(_)));
        assert_eq!(moved, acts, "{text}: a move is an event");
    }
    assert_eq!(run.dictation.durable().focus.row, 0);
    assert_eq!(
        run.dictation.durable().phrases.len(),
        2,
        "a command that cannot act stays words"
    );
}

// covers: REQ-VOICE-011
#[test]
fn a_bangla_command_matches_with_and_without_a_danda() {
    for said in ["মুছে দাও", "মুছে দাও।", "মুছে দাও ।", "মুছে দাও."]
    {
        let mut run = Run::new(|draft| draft.language = "bn".to_owned());
        run.say("বাম আছে");
        let step = run.say(said);
        assert_eq!(Run::spoken(&step), [VoiceCommand::UndoLast], "{said}");
        assert!(run.dictation.durable().phrases.is_empty(), "{said}");
    }
}

// covers: REQ-VOICE-011
#[test]
fn combining_marks_count_as_letters() {
    assert_eq!(normal_form("দাও।"), "দাও");
    assert_eq!(normal_form("কর্"), "কর্", "a closing hasanta is a letter");
    assert_eq!(normal_form("কি॥"), "কি");
    assert_ne!(normal_form("কর্"), normal_form("কর"));
}

// covers: REQ-VOICE-005
#[test]
fn a_text_command_as_a_pattern_is_refused() {
    let mut draft = draft();
    draft.languages[0].patterns = vec![CommandPattern {
        command: VoiceCommand::NewLine,
        prefix: "new".to_owned(),
        middle: String::new(),
    }];
    assert!(Settings::check(&draft).is_err());
}

// covers: REQ-VOICE-009
#[test]
fn a_text_command_at_the_end_of_a_phrase_writes_its_mark_when_switched_on() {
    let mut run = Run::new(|draft| {
        draft.languages[0].trailing_commands = vec![VoiceCommand::NewLine];
    });
    run.say("Left window cracked, new line.");
    run.say("Replace the pane.");
    run.say("draw a new line");
    let item = run.place_as_one();
    assert_eq!(
        item.text.as_str(),
        "Left window cracked,\nReplace the pane. draw a new line"
    );
    assert_eq!(item.forms.len(), 1);
    assert_eq!(item.forms[0].rule, Rule::NewLine);
    assert_eq!(item.forms[0].span.words, WordRange { start: 3, end: 5 });
    assert_eq!(run.dictation.tally().unwrap().withdrawn, 0);
}

// covers: REQ-VOICE-009
#[test]
fn a_text_command_at_the_end_stays_words_unless_switched_on() {
    let mut run = Run::new(|_| {});
    run.say("Left window cracked, new line.");
    let item = run.place_as_one();
    assert_eq!(item.text.as_str(), "Left window cracked, new line.");
    assert!(item.forms.is_empty());
}
