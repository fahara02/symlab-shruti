//! Headings misheard. A spoken heading decides where everything after it goes, so a heading the
//! recogniser misheard ("Sommery." for "Summary") must be put to the person, never guessed and
//! never left to send every later phrase to the wrong field. This file attacks it with the
//! example of the request, short answers that only look close, a name inside a sentence, a second
//! hearing that settles it, a dismissal, the limit at 0, and a journal of the version before.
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
#![allow(clippy::too_many_lines, clippy::cognitive_complexity)]

#[path = "../support/mod.rs"]
mod support;

use shruti_core::*;
use support::checks::Observer;
use support::setup::*;

/// Samples in every part: two seconds.
const LENGTH: usize = 32_000;

/// A dictation, its clock, the checks of every step, and the placement wish awaited.
struct Run {
    dictation: Dictation,
    now: u64,
    observer: Observer,
    place: Option<PlaceWish>,
}

impl Run {
    /// Fields "notes" and "summary" called "Notes" and "Summary" in English.
    fn new(label: &str, change: impl FnOnce(&mut SettingsDraft)) -> Run {
        let (dictation, step) = start_with(|draft| {
            draft.live_words = false;
            draft.layout.fields[0].names = vec![("en".to_owned(), "Notes".to_owned())];
            draft.layout.fields[1].names = vec![("en".to_owned(), "Summary".to_owned())];
            change(draft);
        });
        let mut observer = Observer::new(label.to_owned());
        observer.see(&dictation, &step, true);
        Run {
            dictation,
            now: 0,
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

    fn speak(&mut self, part: u32) -> Vec<HearWish> {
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
        hear_wishes(&steps)
    }

    fn hear(&mut self, wish: WishId, text: &str) -> Step {
        let answer = WishAnswer::Heard {
            text: Spoken::new(text.to_owned()),
            confidence: None,
            provisional: false,
        };
        self.step(&Command::Result { wish, answer })
    }

    /// One hearing of each phrase, one part each.
    fn say_all(&mut self, texts: &[&str]) {
        for (part, text) in texts.iter().enumerate() {
            let wishes = self.speak(part as u32);
            self.hear(wishes[0].id, text);
        }
    }

    /// Places every live word, questions' words too, one item per source, as the core must
    /// take it; a stale wish is answered again.
    fn place_all(&mut self) {
        for _ in 0..3 {
            let Some(wish) = self.place.take() else {
                return;
            };
            let proposal = place_everything_with_questions(self.dictation.board());
            let answer = WishAnswer::Placed(proposal);
            let step = self.step(&Command::Result {
                wish: wish.id,
                answer,
            });
            let refused = step.failures.iter().any(|failure| {
                let Failure::PlacementRefused { why } = failure else {
                    return false;
                };
                *why != PlacementFault::Stale
            });
            assert!(!refused, "{}: {:?}", self.observer.label, step.failures);
        }
    }

    fn questions(&self) -> Vec<Question> {
        self.dictation.board().questions.values().cloned().collect()
    }

    /// The engine's item holding the first word of a part.
    fn item_of(&self, part: u32) -> Item {
        let source = Source::Part(PartNo(part));
        let items = self.dictation.board().items.iter();
        let mut holding = items.filter(|item| item.spans.iter().any(|span| span.source == source));
        holding.next().cloned().expect("an item holds the part")
    }
}

const EXAMPLE: [&str; 3] = [
    "The left window is cracked.",
    "Sommery.",
    "Replace the pane.",
];

// covers: REQ-HEAD-001
#[test]
fn a_misheard_heading_is_asked_and_the_words_after_it_wait_for_the_answer() {
    let mut run = Run::new("the request's example", |_| {});
    run.say_all(&EXAMPLE);
    run.place_all();
    let questions = run.questions();
    assert_eq!(questions.len(), 1, "one question: {questions:?}");
    let question = &questions[0];
    assert_eq!(question.kind, QuestionKind::NearHeading);
    assert_eq!(question.part, PartNo(1));
    assert_eq!(question.words, WordRange { start: 0, end: 1 });
    let options: Vec<&str> = question.options.iter().map(Spoken::as_str).collect();
    assert_eq!(options, ["Sommery.", "summary"]);
    assert_eq!(question.recommended, None);
    let before = run.item_of(0);
    assert_eq!(
        before.certainty,
        Certainty::Certain,
        "the words before stay"
    );
    assert!(before.disputes.is_empty());
    let after = run.item_of(2);
    assert_eq!(
        after.certainty,
        Certainty::ToConfirm,
        "the words after wait"
    );
    assert_eq!(after.disputes, vec![question.id]);
    let phrase = &phrases(&run.dictation)[1];
    assert!(!phrase.doubt.disputed, "no two hearings differ");
}

// covers: REQ-HEAD-001
#[test]
fn choosing_the_name_makes_it_the_heading_and_everything_is_placed_again() {
    let mut run = Run::new("choose the name", |_| {});
    run.say_all(&EXAMPLE);
    run.place_all();
    let id = run.questions()[0].id;
    let step = run.step(&Command::Answer {
        question: id,
        reply: Reply::Choose(1),
    });
    assert_eq!(step.answer, Answer::Taken);
    assert!(run.place.is_some(), "a placement is asked for again");
    run.place_all();
    assert!(run.questions().is_empty());
    let after = run.item_of(2);
    assert!(after.disputes.is_empty());
    assert_eq!(after.certainty, Certainty::Certain, "placed again, settled");
    let sources = &run.dictation.board().sources;
    let named = sources.iter().any(|(source, text)| {
        matches!(source, Source::Amendment(_)) && text.words.iter().any(|w| w.as_str() == "summary")
    });
    assert!(named, "the name stands in the phrase's place");
}

// covers: REQ-HEAD-001
#[test]
fn keeping_the_words_leaves_them_text_and_frees_the_words_after_it() {
    for reply in [Reply::Choose(0), Reply::Dismiss] {
        let mut run = Run::new("keep the words", |_| {});
        run.say_all(&EXAMPLE);
        run.place_all();
        let id = run.questions()[0].id;
        run.step(&Command::Answer {
            question: id,
            reply: reply.clone(),
        });
        run.place_all();
        assert!(run.questions().is_empty());
        assert_eq!(run.item_of(1).text.as_str(), "Sommery.", "{reply:?}");
        assert!(run.item_of(2).disputes.is_empty(), "{reply:?}");
    }
}

// covers: REQ-HEAD-003
#[test]
fn short_answers_and_names_inside_sentences_stay_text_without_a_question() {
    for text in [
        "Not cracked.",
        "No.",
        "Left.",
        "The summary is short.",
        "Summary.",
    ] {
        let mut run = Run::new(text, |_| {});
        run.say_all(&[text]);
        run.place_all();
        assert!(run.questions().is_empty(), "{text}: {:?}", run.questions());
        assert_eq!(run.item_of(0).text.as_str(), text);
    }
}

// covers: REQ-HEAD-004
#[test]
fn a_limit_of_zero_never_asks() {
    let mut run = Run::new("limit 0", |draft| {
        draft.languages[0].near_heading_permille = 0;
    });
    run.say_all(&EXAMPLE);
    run.place_all();
    assert!(run.questions().is_empty());
}

// covers: REQ-HEAD-004
#[test]
fn a_limit_out_of_range_is_refused_by_the_check() {
    let mut draft = draft();
    draft.languages[0].near_heading_permille = 501;
    let problems = Settings::check(&draft).unwrap_err();
    assert!(problems.contains(&SettingsProblem::OutOfRange {
        name: "near_heading_permille",
        value: 501
    }));
}

// covers: REQ-HEAD-005
#[test]
fn a_second_hearing_with_the_exact_name_settles_it_without_a_question() {
    let mut run = Run::new("second hearing", |draft| draft.second_hearing = true);
    for (part, (first, second)) in [
        ("The left window is cracked.", "The left window is cracked."),
        ("Sommery.", "Summary."),
        ("Replace the pane.", "Replace the pane."),
    ]
    .into_iter()
    .enumerate()
    {
        let wishes = run.speak(part as u32);
        assert_eq!(wishes.len(), 2, "both recognisers are asked");
        run.hear(wishes[0].id, first);
        run.hear(wishes[1].id, second);
    }
    run.place_all();
    assert!(run.questions().is_empty(), "{:?}", run.questions());
    let phrase = &phrases(&run.dictation)[1];
    assert_eq!(phrase.text.as_str(), "Summary.");
    assert_eq!(
        phrase.recogniser,
        RecogniserNo(1),
        "the second hearing wrote it"
    );
    assert!(run.item_of(2).disputes.is_empty());
}

// covers: REQ-HEAD-005
#[test]
fn a_second_hearing_that_is_close_too_does_not_settle_it() {
    let mut run = Run::new("second close", |draft| draft.second_hearing = true);
    let wishes = run.speak(0);
    run.hear(wishes[0].id, "Sommery.");
    run.hear(wishes[1].id, "Summery.");
    let questions = run.questions();
    assert_eq!(questions.len(), 1);
    assert_eq!(questions[0].kind, QuestionKind::NearHeading);
    assert_eq!(phrases(&run.dictation)[0].text.as_str(), "Sommery.");
}

// covers: REQ-HEAD-004
#[test]
fn a_journal_of_encoding_version_five_still_reads_with_the_limit_off() {
    let mut run = Run::new("journal 5", |_| {});
    run.say_all(&EXAMPLE);
    let mut journal = run.dictation.encoded().bytes().to_vec();
    assert_eq!(journal[0], 6, "this version writes version 6");
    for code in ["en", "bn"] {
        let language = run.dictation.settings().language(code).unwrap();
        let mut whole = Encoder::new();
        language.encode(&mut whole);
        let mut limit = Encoder::new();
        language.near_heading().encode(&mut limit);
        let (whole, limit) = (&whole.bytes()[1..], &limit.bytes()[1..]);
        let at = journal
            .windows(whole.len())
            .position(|window| window == whole)
            .expect("the language is in the journal");
        let end = at + whole.len();
        journal.drain(end - limit.len()..end);
    }
    journal[0] = 5;
    let events = decode_events(&journal).expect("a journal of version 5 reads");
    let EventKind::Started(settings) = &events[0].kind else {
        panic!("the first event starts the dictation");
    };
    let english = settings.language("en").unwrap();
    assert_eq!(english.near_heading().get(), 0, "as it ran: never asked");
    assert_eq!(events.len(), run.dictation.events().len());
    let mut unknown = journal.clone();
    unknown[0] = 4;
    assert_eq!(
        decode_events(&unknown),
        Err(DecodeError::UnknownVersion { found: 4 })
    );
}

// Deliberate break: in crates/shruti-core/src/dictation/advance.rs, never raise the question
// (`near_heading(…).filter(|_| !disputed)` -> `.filter(|_| false)`):
// `a_misheard_heading_is_asked_and_the_words_after_it_wait_for_the_answer` fails.
