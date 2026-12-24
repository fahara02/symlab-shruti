//! Guarantee 10, Doubt is shown: provisional, fallback, low-confidence or disputed text is never
//! presented as settled. This file attacks it with fallback text, hearings that differ in side,
//! negation or number, answers in a foreign script, low confidence, second hearings that never
//! come, placers that call doubtful words certain, and word lists of the wrong language.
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
#![allow(dead_code)]

#[path = "../support/mod.rs"]
mod support;

use shruti_core::*;
use support::checks::Observer;
use support::rng::Rng;
use support::setup::*;

/// Samples in every part: two seconds, room for sixteen words.
const LENGTH: usize = 32_000;

/// The recognisers of `draft()`: the first, then the fallback.
const CLOUD: RecogniserNo = RecogniserNo(0);
const LOCAL: RecogniserNo = RecogniserNo(1);

/// A dictation, its clock, the checks of every step, and the placement wish awaited.
struct Run {
    dictation: Dictation,
    now: u64,
    observer: Observer,
    place: Option<PlaceWish>,
}

impl Run {
    fn new(label: &str, change: impl FnOnce(&mut SettingsDraft)) -> Run {
        let (dictation, step) = start_with(|draft| {
            draft.live_words = false;
            change(draft);
        });
        let mut observer = Observer::new(label.to_owned());
        observer.see(&dictation, &step, true);
        Run {
            dictation,
            now: 0,
            observer,
            place: None,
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

    /// Lets `ms` pass.
    fn wait(&mut self, ms: u64) -> Step {
        self.now += ms;
        self.step(&Command::Tick)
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

    fn hear(&mut self, wish: WishId, text: &str, confidence: Option<u16>) -> Step {
        let answer = WishAnswer::Heard {
            text: Spoken::new(text.to_owned()),
            confidence: confidence.map(|value| Permille::new(value).unwrap()),
            provisional: false,
        };
        self.step(&Command::Result { wish, answer })
    }

    fn fail(&mut self, wish: WishId) -> Step {
        let answer = WishAnswer::Failed(WishFailed::Unavailable);
        self.step(&Command::Result { wish, answer })
    }

    fn say(&mut self, part: u32, text: &str) -> Step {
        let wishes = self.speak(part);
        self.hear(wishes[0].id, text, None)
    }

    fn say_twice(&mut self, part: u32, first: &str, second: &str) -> Step {
        let wishes = self.speak(part);
        assert_eq!(wishes.len(), 2, "both recognisers are asked at once");
        assert_eq!((wishes[0].recogniser, wishes[1].recogniser), (CLOUD, LOCAL));
        self.hear(wishes[0].id, first, None);
        self.hear(wishes[1].id, second, None)
    }

    fn place(&mut self, proposal: Proposal) -> Step {
        let wish = self.place.take().expect("a placement is awaited");
        let answer = WishAnswer::Placed(proposal);
        self.step(&Command::Result {
            wish: wish.id,
            answer,
        })
    }

    fn place_all(&mut self) -> Step {
        let proposal = place_everything(self.dictation.board());
        self.place(proposal)
    }

    fn phrase(&self, part: u32) -> Phrase {
        let all = phrases(&self.dictation);
        all.into_iter()
            .find(|phrase| phrase.part == PartNo(part))
            .expect("a phrase")
    }

    fn certainties(&self) -> Vec<Certainty> {
        self.dictation
            .board()
            .items
            .iter()
            .map(|item| item.certainty)
            .collect()
    }

    fn questions(&self) -> Vec<Question> {
        self.dictation.board().questions.values().cloned().collect()
    }
}

fn span(part: u32, start: u32, end: u32) -> Span {
    Span {
        source: Source::Part(PartNo(part)),
        words: WordRange { start, end },
    }
}

fn notes(certainty: Certainty, spans: Vec<Span>) -> ProposedItem {
    ProposedItem {
        keep: None,
        place: Place::Field {
            field: FieldId("notes".to_owned()),
            row: 0,
        },
        certainty,
        spans,
    }
}

fn asked(dictation: &Dictation) -> usize {
    let events = dictation.events().iter();
    events
        .filter(|event| matches!(event.kind, EventKind::Asked(_)))
        .count()
}

// covers: REQ-DOUBT-001, REQ-DOUBT-005
#[test]
fn text_of_the_fallback_is_provisional_and_shown_to_confirm() {
    let mut run = Run::new("fallback", |_| {});
    let wishes = run.speak(0);
    assert_eq!(wishes.len(), 1);
    let step = run.fail(wishes[0].id);
    let next = hear_wishes(std::slice::from_ref(&step));
    assert_eq!(next.len(), 1, "the fallback is asked next");
    assert_eq!(next[0].recogniser, LOCAL);
    run.hear(next[0].id, "the left door", Some(990));
    let phrase = run.phrase(0);
    assert_eq!(phrase.recogniser, LOCAL);
    assert!(phrase.doubt.provisional);
    assert!(!phrase.doubt.is_settled());
    run.place_all();
    assert_eq!(
        run.certainties(),
        [Certainty::ToConfirm],
        "the placer said certain"
    );
}

// covers: REQ-DOUBT-001
#[test]
fn a_first_recogniser_that_never_answers_gives_way_to_provisional_fallback_text() {
    let mut run = Run::new("silent cloud", |_| {});
    let wishes = run.speak(0);
    let step = run.wait(6_100);
    assert!(step.failures.contains(&Failure::HearingTimedOut {
        part: PartNo(0),
        recogniser: CLOUD,
    }));
    let next = hear_wishes(std::slice::from_ref(&step));
    assert_eq!(next[0].recogniser, LOCAL);
    run.hear(next[0].id, "fine", None);
    assert!(run.phrase(0).doubt.provisional);
    let late = run.hear(wishes[0].id, "fine", None);
    assert_eq!(late.answer, Answer::Ignored(Ignored::LateAnswer));
}

// covers: REQ-DOUBT-001, REQ-DOUBT-005
#[test]
fn text_of_the_first_recogniser_is_settled_and_keeps_the_placers_certainty() {
    let mut run = Run::new("settled", |_| {});
    run.say(0, "the small door");
    assert!(run.phrase(0).doubt.is_settled());
    run.place(Proposal {
        forms: Vec::new(),
        items: vec![
            notes(Certainty::Certain, vec![span(0, 0, 2)]),
            notes(Certainty::ToConfirm, vec![span(0, 2, 3)]),
        ],
    });
    assert_eq!(
        run.certainties(),
        [Certainty::Certain, Certainty::ToConfirm]
    );
}

/// Two hearings, what the question should be: its kind, words and options.
struct Case {
    first: &'static str,
    second: &'static str,
    kind: QuestionKind,
    words: (u32, u32),
    options: [&'static str; 2],
}

// covers: REQ-DOUBT-002
#[test]
fn hearings_that_differ_in_side_negation_or_number_raise_a_question() {
    let cases = [
        Case {
            first: "rust in the left door",
            second: "rust in the right door",
            kind: QuestionKind::HeardDifferently,
            words: (3, 4),
            options: ["left", "right"],
        },
        Case {
            first: "there is no water",
            second: "there is water",
            kind: QuestionKind::HeardOnce,
            words: (2, 3),
            options: ["no", ""],
        },
        Case {
            first: "there is water",
            second: "there is no water",
            kind: QuestionKind::HeardOnce,
            words: (2, 2),
            options: ["", "no"],
        },
        Case {
            first: "size 12 mm",
            second: "size 15 mm",
            kind: QuestionKind::HeardDifferently,
            words: (1, 2),
            options: ["12", "15"],
        },
        Case {
            first: "dust not seen",
            second: "dust seen",
            kind: QuestionKind::HeardOnce,
            words: (1, 2),
            options: ["not", ""],
        },
        Case {
            first: "no no water",
            second: "no water",
            kind: QuestionKind::HeardOnce,
            words: (1, 2),
            options: ["no", ""],
        },
        Case {
            first: "the Left, door",
            second: "the RIGHT door",
            kind: QuestionKind::HeardDifferently,
            words: (1, 2),
            options: ["Left,", "RIGHT"],
        },
    ];
    for case in cases {
        let label = format!("{} / {}", case.first, case.second);
        let mut run = Run::new(&label, |draft| draft.second_hearing = true);
        run.say_twice(0, case.first, case.second);
        let phrase = run.phrase(0);
        assert_eq!(
            phrase.text.as_str(),
            case.first,
            "{label}: the first in order writes"
        );
        assert!(phrase.doubt.disputed, "{label}");
        assert!(!phrase.doubt.is_settled(), "{label}");
        let questions = run.questions();
        assert_eq!(questions.len(), 1, "{label}");
        let question = &questions[0];
        assert_eq!(question.kind, case.kind, "{label}");
        assert_eq!(
            (question.words.start, question.words.end),
            case.words,
            "{label}"
        );
        let options: Vec<&str> = question.options.iter().map(Spoken::as_str).collect();
        assert_eq!(options, case.options, "{label}");
    }
}

// covers: REQ-DOUBT-002
#[test]
fn each_decisive_difference_raises_its_own_question() {
    let mut run = Run::new("several", |draft| draft.second_hearing = true);
    run.say_twice(0, "left door no water size 12", "right door water size 15");
    let questions = run.questions();
    assert_eq!(questions.len(), 3);
    let words: Vec<(u32, u32)> = questions
        .iter()
        .map(|q| (q.words.start, q.words.end))
        .collect();
    assert_eq!(words, [(0, 1), (2, 3), (5, 6)]);
}

// covers: REQ-DOUBT-002
#[test]
fn other_differences_raise_no_question_and_leave_the_phrase_settled() {
    let pairs = [
        ("a small dust", "a tiny dust"),
        ("the left door", "the left door"),
        ("the Left, door.", "the left door"),
        ("the door is fine", "door is fine"),
        ("no no water", "no no water"),
        ("left", "left and more words here"),
    ];
    for (first, second) in pairs {
        let label = format!("{first} / {second}");
        let mut run = Run::new(&label, |draft| draft.second_hearing = true);
        run.say_twice(0, first, second);
        let phrase = run.phrase(0);
        assert!(!phrase.doubt.disputed, "{label}");
        assert!(phrase.doubt.is_settled(), "{label}");
        assert_eq!(asked(&run.dictation), 0, "{label}");
    }
}

// covers: REQ-DOUBT-002, REQ-DOUBT-005
#[test]
fn a_dispute_past_the_limit_of_questions_is_still_shown() {
    let mut run = Run::new("no room", |draft| {
        draft.second_hearing = true;
        draft.limits.questions_max = 0;
    });
    run.say_twice(0, "the left door", "the right door");
    let phrase = run.phrase(0);
    assert!(phrase.doubt.disputed);
    assert!(!phrase.doubt.is_settled());
    assert_eq!(asked(&run.dictation), 0, "no room for a question");
    run.place_all();
    assert_eq!(run.certainties(), [Certainty::ToConfirm]);
}

// covers: REQ-DOUBT-002
#[test]
fn disputes_beyond_the_limit_mark_the_phrase_once_questions_run_out() {
    let mut run = Run::new("limit one", |draft| {
        draft.second_hearing = true;
        draft.limits.questions_max = 1;
    });
    run.say_twice(0, "left door", "right door");
    run.say_twice(1, "size 12", "size 15");
    assert_eq!(asked(&run.dictation), 1);
    assert!(run.phrase(0).doubt.disputed);
    assert!(run.phrase(1).doubt.disputed);
    run.say_twice(2, "same words", "same words");
    assert!(!run.phrase(2).doubt.disputed);
}

// covers: REQ-DOUBT-003
#[test]
fn an_answer_in_a_foreign_script_is_refused_and_the_next_recogniser_is_asked() {
    let mut run = Run::new("foreign", |_| {});
    let wishes = run.speak(0);
    let step = run.hear(wishes[0].id, "левое колено", Some(1000));
    assert_eq!(step.answer, Answer::Taken);
    assert!(step.failures.contains(&Failure::AnswerRefused {
        part: PartNo(0),
        recogniser: CLOUD,
        why: AnswerFault::ForeignScript,
    }));
    let next = hear_wishes(std::slice::from_ref(&step));
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].recogniser, LOCAL);
    assert!(
        phrases(&run.dictation).is_empty(),
        "the foreign text became no phrase"
    );
    run.hear(next[0].id, "the left door", None);
    let phrase = run.phrase(0);
    assert_eq!(phrase.text.as_str(), "the left door");
    assert!(phrase.doubt.provisional);
}

// covers: REQ-DOUBT-003
#[test]
fn a_foreign_answer_from_every_recogniser_writes_no_phrase() {
    let mut run = Run::new("all foreign", |_| {});
    let wishes = run.speak(0);
    let step = run.hear(wishes[0].id, "привет мир", None);
    let next = hear_wishes(std::slice::from_ref(&step));
    let step = run.hear(next[0].id, "как дела", None);
    assert!(phrases(&run.dictation).is_empty());
    assert!(kinds(&[step]).iter().any(|kind| matches!(
        kind,
        EventKind::NotHeard(NotHeard {
            reason: NotHeardReason::AllFailed,
            ..
        })
    )));
}

// covers: REQ-DOUBT-003
#[test]
fn a_few_foreign_letters_below_the_share_are_taken() {
    let mut run = Run::new("few foreign", |_| {});
    let step = run.say(0, "left door я");
    assert!(step.failures.is_empty());
    let phrase = run.phrase(0);
    assert_eq!(phrase.text.as_str(), "left door я");
    assert_eq!(phrase.recogniser, CLOUD);
}

// covers: REQ-DOUBT-003, REQ-DOUBT-006
#[test]
fn latin_text_for_a_bangla_part_is_refused() {
    let mut run = Run::new("latin in bangla", |_| {});
    run.step(&Command::Language {
        code: "bn".to_owned(),
    });
    let wishes = run.speak(0);
    assert_eq!(wishes[0].language, "bn");
    let step = run.hear(wishes[0].id, "left door", None);
    assert!(step.failures.contains(&Failure::AnswerRefused {
        part: PartNo(0),
        recogniser: CLOUD,
        why: AnswerFault::ForeignScript,
    }));
}

// covers: REQ-DOUBT-004, REQ-DOUBT-005
#[test]
fn confidence_below_the_setting_marks_the_phrase_low() {
    for (confidence, low) in [
        (Some(0), true),
        (Some(599), true),
        (Some(600), false),
        (Some(1000), false),
        (None, false),
    ] {
        let label = format!("{confidence:?}");
        let mut run = Run::new(&label, |draft| draft.low_confidence_permille = 600);
        let wishes = run.speak(0);
        run.hear(wishes[0].id, "the left door", confidence);
        let phrase = run.phrase(0);
        assert_eq!(phrase.doubt.low_confidence, low, "{label}");
        assert_eq!(phrase.doubt.is_settled(), !low, "{label}");
        run.place_all();
        let expected = if low {
            Certainty::ToConfirm
        } else {
            Certainty::Certain
        };
        assert_eq!(run.certainties(), [expected], "{label}");
    }
}

// covers: REQ-DOUBT-004
#[test]
fn a_zero_setting_never_marks_confidence_low() {
    let mut run = Run::new("never low", |_| {});
    let wishes = run.speak(0);
    run.hear(wishes[0].id, "fine", Some(0));
    assert!(!run.phrase(0).doubt.low_confidence);
}

// covers: REQ-DOUBT-004, REQ-DOUBT-005
#[test]
fn a_second_hearing_that_fails_marks_the_phrase_unchecked() {
    let mut run = Run::new("unchecked", |draft| draft.second_hearing = true);
    let wishes = run.speak(0);
    run.hear(wishes[0].id, "the left door", None);
    run.fail(wishes[1].id);
    let phrase = run.phrase(0);
    assert!(phrase.doubt.unchecked);
    assert!(!phrase.doubt.provisional);
    run.place_all();
    assert_eq!(run.certainties(), [Certainty::ToConfirm]);
}

// covers: REQ-DOUBT-004
#[test]
fn a_second_hearing_that_never_comes_marks_the_phrase_unchecked() {
    let mut run = Run::new("unchecked late", |draft| draft.second_hearing = true);
    let wishes = run.speak(0);
    run.hear(wishes[0].id, "the left door", None);
    assert!(
        phrases(&run.dictation).is_empty(),
        "the second hearing is awaited"
    );
    run.wait(6_100);
    assert!(run.phrase(0).doubt.unchecked);
}

// covers: REQ-DOUBT-004
#[test]
fn a_second_hearing_in_a_foreign_script_marks_the_phrase_unchecked() {
    let mut run = Run::new("unchecked foreign", |draft| draft.second_hearing = true);
    let wishes = run.speak(0);
    run.hear(wishes[0].id, "the left door", None);
    run.hear(wishes[1].id, "левое колено", None);
    let phrase = run.phrase(0);
    assert!(phrase.doubt.unchecked);
    assert!(!phrase.doubt.disputed);
}

// covers: REQ-DOUBT-004
#[test]
fn two_hearings_that_agree_are_checked() {
    let mut run = Run::new("checked", |draft| draft.second_hearing = true);
    run.say_twice(0, "the left door", "the left door");
    assert!(run.phrase(0).doubt.is_settled());
}

// covers: REQ-DOUBT-005
#[test]
fn an_item_with_one_doubtful_word_is_to_confirm_and_a_settled_one_stays_certain() {
    let mut run = Run::new("mixed", |draft| draft.low_confidence_permille = 500);
    run.say(0, "settled words");
    let wishes = run.speak(1);
    run.hear(wishes[0].id, "doubtful words", Some(100));
    run.place(Proposal {
        forms: Vec::new(),
        items: vec![
            notes(Certainty::Certain, vec![span(0, 0, 2)]),
            notes(Certainty::Certain, vec![span(1, 1, 2)]),
        ],
    });
    assert_eq!(
        run.certainties(),
        [Certainty::Certain, Certainty::ToConfirm]
    );
    run.say(2, "more");
    run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(
            Certainty::Certain,
            vec![span(0, 0, 2), span(1, 0, 1)],
        )],
    });
    assert_eq!(run.certainties(), [Certainty::ToConfirm]);
}

// covers: REQ-DOUBT-006
#[test]
fn a_hearing_wish_carries_its_own_languages_word_list_only() {
    let mut run = Run::new("word lists", |draft| {
        draft.second_hearing = true;
        draft.languages[1].words = vec!["শব্দ".to_owned()];
    });
    let english = run.speak(0);
    for wish in &english {
        assert_eq!(wish.language, "en");
        assert_eq!(&*wish.words, ["listed".to_owned()]);
    }
    run.hear(english[0].id, "listed", None);
    run.hear(english[1].id, "listed", None);
    let step = run.step(&Command::Language {
        code: "bn".to_owned(),
    });
    assert_eq!(step.answer, Answer::Taken);
    let bangla = run.speak(1);
    assert_eq!(bangla.len(), 2);
    for wish in &bangla {
        assert_eq!(wish.language, "bn");
        assert_eq!(&*wish.words, ["শব্দ".to_owned()]);
        assert!(!wish.words.iter().any(|word| word == "listed"));
    }
    run.step(&Command::Language {
        code: "en".to_owned(),
    });
    let back = run.speak(2);
    assert_eq!(&*back[0].words, ["listed".to_owned()]);
}

// covers: REQ-DOUBT-006, REQ-DOUBT-002
#[test]
fn decisive_words_belong_to_their_language() {
    let mut run = Run::new("bangla decisive", |draft| draft.second_hearing = true);
    run.step(&Command::Language {
        code: "bn".to_owned(),
    });
    run.say_twice(0, "বাম আছে", "ডান আছে");
    assert!(
        !run.phrase(0).doubt.disputed,
        "sides are not decisive in these settings"
    );
    run.say_twice(1, "না আছে", "আছে");
    assert!(run.phrase(1).doubt.disputed, "the negation is");
    assert_eq!(run.questions().len(), 1);
    assert_eq!(run.questions()[0].kind, QuestionKind::HeardOnce);
}

// covers: REQ-DOUBT-001, REQ-DOUBT-002, REQ-DOUBT-004, REQ-DOUBT-005
#[test]
fn seeded_hearings_never_show_doubt_as_settled() {
    let words = ["the", "left", "right", "no", "12", "15", "door", "water"];
    for seed in 0..400_u64 {
        let mut rng = Rng::new(seed);
        let label = format!("seed {seed}");
        let second = rng.chance(600);
        let mut run = Run::new(&label, |draft| {
            draft.second_hearing = second;
            draft.low_confidence_permille = 500;
        });
        for part in 0..4 {
            let count = rng.between(1, 6);
            let first: Vec<&str> = (0..count).map(|_| *rng.pick(&words)).collect();
            let first = first.join(" ");
            let other = if rng.chance(500) {
                first.clone()
            } else {
                first
                    .replace("left", "right")
                    .replace("no ", "")
                    .replace("12", "15")
            };
            let wishes = run.speak(part);
            let first_fails = rng.chance(300);
            let confidence = rng.below(1001) as u16;
            let mut by_fallback = false;
            let step = if first_fails {
                run.fail(wishes[0].id)
            } else {
                run.hear(wishes[0].id, &first, Some(confidence))
            };
            let mut second_came = false;
            if second {
                if rng.chance(800) {
                    run.hear(wishes[1].id, &other, None);
                    second_came = !first_fails;
                    by_fallback = first_fails;
                } else {
                    run.fail(wishes[1].id);
                }
            } else if first_fails {
                let next = hear_wishes(std::slice::from_ref(&step));
                run.hear(next[0].id, &other, None);
                by_fallback = true;
            }
            let Some(phrase) = phrases(&run.dictation)
                .into_iter()
                .find(|p| p.part.0 == part)
            else {
                assert!(
                    first_fails && second,
                    "{label}: a heard part wrote no phrase"
                );
                continue;
            };
            assert_eq!(phrase.doubt.provisional, by_fallback, "{label}");
            let low = !first_fails && confidence < 500;
            assert_eq!(phrase.doubt.low_confidence, low, "{label}");
            assert_eq!(phrase.doubt.unchecked, second && !second_came, "{label}");
            let differs = second_came && first != other;
            assert_eq!(phrase.doubt.disputed, differs, "{label}: {first} / {other}");
            if run.place.is_some() {
                run.place_all();
            }
        }
    }
}

// Deliberate break: in crates/shruti-core/src/dictation/advance.rs, `phrase_of`, mark the wrong
// recogniser's text provisional (`.is_some_and(|r| r.is_fallback())` →
// `.is_some_and(|r| !r.is_fallback())`): fallback text then looks settled.
// Caught by text_of_the_fallback_is_provisional_and_shown_to_confirm (and the observer's own
// "fallback text not provisional" check in every test that reaches the fallback).
