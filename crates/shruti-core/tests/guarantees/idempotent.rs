//! Guarantee 5, Idempotent: a frame, cut, answer or stop sent twice counts once; a phrase is
//! never written or placed twice, and a committed part is never heard again. This file plays one
//! whole dictation (frames, cuts, two hearings, a question, placements, an edit, pause, discard,
//! undo and stop) with every command sent once, twice and three times, with each single command
//! doubled, and with random repeats and late replays, and compares the events byte for byte; it
//! rebuilds the dictation after every step and sends the committed parts and old answers again.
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
#![allow(
    clippy::wildcard_enum_match_arm,
    clippy::too_many_arguments,
    clippy::type_complexity
)]

#[path = "../support/mod.rs"]
mod support;

use std::collections::BTreeSet;

use shruti_core::*;
use support::rng::Rng;
use support::setup::*;

/// One second of sound at 16 kHz.
const SECOND: usize = 16_000;

/// The first sample of a part in the script.
fn start_of(part: u32) -> u64 {
    u64::from(part) * 20_000
}

/// One thing the client does.
#[derive(Clone, Debug)]
enum Act {
    Frame(u32, usize),
    Cut(u32),
    Hear(u32, usize, &'static str),
    Place,
    EditFirst,
    Reply(u32, Reply),
    Pause,
    Unpause,
    Focus,
    Discard(u32),
    Undo(u32),
    Stop(u32),
    Tick(u64),
}

/// The frames of a part, then its cut.
fn spoken(part: u32, frames: usize) -> Vec<Act> {
    let mut acts: Vec<Act> = (0..frames).map(|index| Act::Frame(part, index)).collect();
    acts.push(Act::Cut(part));
    acts
}

/// A whole dictation that uses every command that must count once.
fn script() -> Vec<Act> {
    let mut acts = vec![Act::Focus];
    acts.extend(spoken(0, 10));
    acts.extend([
        Act::Hear(0, 0, "the left water"),
        Act::Hear(0, 1, "the right water"),
        Act::Place,
        Act::Reply(0, Reply::Choose(1)),
        Act::Place,
        Act::EditFirst,
        Act::Place,
        Act::Pause,
        Act::Unpause,
    ]);
    acts.extend((0..5).map(|index| Act::Frame(1, index)));
    acts.push(Act::Discard(1));
    acts.extend(spoken(2, 10));
    acts.extend([
        Act::Hear(2, 0, "small dust seen"),
        Act::Hear(2, 1, "small dust seen"),
        Act::Place,
        Act::Undo(2),
        Act::Place,
    ]);
    acts.extend(spoken(3, 10));
    acts.extend([
        Act::Hear(3, 0, "normal"),
        Act::Hear(3, 1, "normal"),
        Act::Stop(4),
        Act::Place,
        Act::Tick(30_000),
    ]);
    acts
}

fn settings() -> Settings {
    settings_with(|draft| {
        draft.live_words = false;
        draft.second_hearing = true;
    })
}

/// A client that plays acts against a dictation and remembers every wish it was given.
struct Client {
    dictation: Dictation,
    wishes: Vec<Wish>,
    answered: BTreeSet<WishId>,
    clock: u64,
    sent: Vec<Command>,
}

impl Client {
    fn new() -> Client {
        let (dictation, step) = Dictation::start(settings(), TimeMs(0));
        let mut client = Client {
            dictation,
            wishes: Vec::new(),
            answered: BTreeSet::new(),
            clock: 0,
            sent: Vec::new(),
        };
        client.wishes.extend(step.wishes);
        client
    }

    /// The command for an act now, when it has one.
    fn command(&mut self, act: &Act) -> Option<Command> {
        let command = match act {
            Act::Frame(part, index) => {
                Command::Sound(frames(*part, start_of(*part), SECOND).remove(*index))
            }
            Act::Cut(part) => Command::Cut {
                part: PartNo(*part),
                part_start: SampleOffset(start_of(*part)),
                length: Samples(SECOND as u64),
                voiced: true,
            },
            Act::Hear(part, nth, text) => {
                let wish = hear_of(&self.wishes, *part).get(*nth)?.id;
                let text = Spoken::new((*text).to_owned());
                let answer = WishAnswer::Heard {
                    text,
                    confidence: None,
                    provisional: false,
                };
                Command::Result { wish, answer }
            }
            Act::Place => {
                let wish = self.wishes.iter().rev().find_map(|wish| match wish {
                    Wish::Place(place) if !self.answered.contains(&place.id) => Some(place.id),
                    _ => None,
                })?;
                self.answered.insert(wish);
                let answer = WishAnswer::Placed(place_everything(self.dictation.board()));
                Command::Result { wish, answer }
            }
            Act::EditFirst => {
                let board = self.dictation.board();
                let first = board
                    .items
                    .iter()
                    .find(|item| item.owner == Owner::Engine)?;
                Command::Edited {
                    items: vec![first.id],
                }
            }
            Act::Reply(question, reply) => Command::Answer {
                question: QuestionId(*question),
                reply: reply.clone(),
            },
            Act::Pause => Command::Pause,
            Act::Unpause => Command::Unpause,
            Act::Focus => Command::Focus(Focus {
                field: Some(FieldId("summary".to_owned())),
                row: 0,
                only: false,
            }),
            Act::Discard(part) => Command::Discard {
                part: PartNo(*part),
            },
            Act::Undo(part) => Command::Undo {
                part: Some(PartNo(*part)),
            },
            Act::Stop(next) => Command::Stop {
                next_part: PartNo(*next),
            },
            Act::Tick(_) => Command::Tick,
        };
        Some(command)
    }

    /// Sends a command; keeps its wishes.
    fn send(&mut self, command: &Command) -> Step {
        let step = self.dictation.step(TimeMs(self.clock), command);
        assert!(
            !matches!(step.answer, Answer::Fault(_)),
            "fault after {command:?}"
        );
        self.wishes.extend(step.wishes.iter().cloned());
        step
    }

    /// Plays one act `times` times; checks that every repeat changed nothing.
    fn play(&mut self, act: &Act, times: usize) {
        self.clock += match act {
            Act::Tick(ms) => *ms,
            _ => 100,
        };
        let Some(command) = self.command(act) else {
            return;
        };
        self.send(&command);
        for _ in 1..times {
            let step = self.send(&command);
            assert_repeat_changed_nothing(&command, &step);
        }
        if !matches!(command, Command::Tick) {
            self.sent.push(command);
        }
    }
}

/// The hearing wishes of a part, in the order they were made.
fn hear_of(wishes: &[Wish], part: u32) -> Vec<HearWish> {
    wishes
        .iter()
        .filter_map(|wish| match wish {
            Wish::Hear(hear) if hear.part == PartNo(part) => Some(hear.clone()),
            _ => None,
        })
        .collect()
}

/// A command sent again caused nothing.
fn assert_repeat_changed_nothing(command: &Command, step: &Step) {
    let counted_once = match step.answer {
        Answer::AlreadyHad | Answer::Ignored(_) | Answer::Refused(Refused::Finished) => true,
        Answer::Taken => matches!(command, Command::Tick),
        Answer::Refused(_) | Answer::Fault(_) => false,
    };
    assert!(counted_once, "{command:?} again answered {:?}", step.answer);
    assert!(step.events.is_empty(), "{command:?} again made events");
    assert!(step.wishes.is_empty(), "{command:?} again made wishes");
}

/// Plays the script, sending act `index` `times(index)` times.
fn run(times: impl Fn(usize) -> usize) -> Client {
    let mut client = Client::new();
    for (index, act) in script().iter().enumerate() {
        client.play(act, times(index));
    }
    client
}

/// The baseline: every act once.
fn once() -> Client {
    let client = run(|_| 1);
    assert!(client.dictation.is_finished(), "the script finishes");
    assert_eq!(client.dictation.fault(), None);
    client
}

// covers: REQ-IDEM-001, REQ-IDEM-003
#[test]
fn every_command_sent_twice_or_three_times_counts_once() {
    let baseline = once();
    let kinds: Vec<u8> = baseline
        .dictation
        .events()
        .iter()
        .map(|e| e.kind.tag())
        .collect();
    for tag in [3, 5, 9, 10, 11, 12, 13, 14, 15, 16, 17] {
        assert!(
            kinds.contains(&tag),
            "the script makes an event of kind {tag}"
        );
    }
    for times in [2, 3] {
        let again = run(|_| times);
        assert_eq!(
            again.dictation.events(),
            baseline.dictation.events(),
            "every command {times} times"
        );
        assert_eq!(
            again.dictation.encoded().bytes(),
            baseline.dictation.encoded().bytes()
        );
        assert_eq!(again.dictation.durable(), baseline.dictation.durable());
    }
}

// covers: REQ-IDEM-001
#[test]
fn doubling_any_single_command_changes_nothing() {
    let baseline = once().dictation.encoded().bytes().to_vec();
    for doubled in 0..script().len() {
        let again = run(|index| if index == doubled { 2 } else { 1 });
        assert!(
            again.dictation.encoded().bytes() == baseline.as_slice(),
            "act {doubled} ({:?}) doubled changed the events",
            script()[doubled]
        );
    }
}

// covers: REQ-IDEM-001, REQ-IDEM-003
#[test]
fn seeded_repeats_and_late_replays_change_nothing() {
    let baseline = once().dictation.encoded().bytes().to_vec();
    for seed in 0..300_u64 {
        let mut rng = Rng::new(seed);
        let mut client = Client::new();
        for act in script() {
            let times = rng.between(1, 3) as usize;
            client.play(&act, times);
            if rng.chance(400) && !client.sent.is_empty() {
                let old = rng.pick(&client.sent).clone();
                if !matches!(old, Command::Pause | Command::Unpause | Command::Focus(_)) {
                    let step = client.send(&old);
                    assert_repeat_changed_nothing(&old, &step);
                }
            }
        }
        assert!(
            client.dictation.encoded().bytes() == baseline.as_slice(),
            "seed {seed}: repeats changed the events"
        );
    }
}

// covers: REQ-IDEM-001
#[test]
fn a_phrase_is_written_once_and_placed_once() {
    let client = run(|_| 3);
    let events = client.dictation.events();
    let phrases: Vec<PartNo> = events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Phrase(phrase) => Some(phrase.part),
            _ => None,
        })
        .collect();
    assert_eq!(phrases, vec![PartNo(0), PartNo(2), PartNo(3)]);
    let revisions: Vec<Revision> = events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Placed(placement) => Some(placement.revision),
            _ => None,
        })
        .collect();
    let expected: Vec<Revision> = (1..=revisions.len() as u64).map(Revision).collect();
    assert_eq!(revisions, expected, "each placement once, in order");
}

/// Answers every hearing wish of a part with `text`.
fn hear_all(dictation: &mut Dictation, at: u64, steps: &[Step], text: &str) -> Vec<Step> {
    hear_wishes(steps)
        .iter()
        .map(|wish| heard(dictation, at, wish.id, text))
        .collect()
}

/// Sends a whole part again and checks that each frame and the cut count as already had and
/// ask no hearing.
fn assert_part_already_had(dictation: &mut Dictation, at: u64, part: u32, label: &str) {
    let steps = speak(dictation, at, part, start_of(part), SECOND);
    let answer = if dictation.is_finished() {
        Answer::Refused(Refused::Finished)
    } else {
        Answer::AlreadyHad
    };
    for step in &steps {
        assert_eq!(step.answer, answer, "{label}: part {part}");
        assert!(step.events.is_empty(), "{label}: part {part} made events");
    }
    assert!(
        hear_wishes(&steps).is_empty(),
        "{label}: part {part} heard again"
    );
}

// covers: REQ-IDEM-002
#[test]
fn a_committed_part_is_never_heard_again() {
    let mut dictation = start();
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    hear_all(&mut dictation, 100, &steps, "the left water");
    assert_eq!(phrases(&dictation).len(), 1);
    assert_part_already_had(&mut dictation, 200, 0, "running");
    let discard = dictation.step(TimeMs(300), &Command::Discard { part: PartNo(0) });
    assert_eq!(discard.answer, Answer::AlreadyHad);
    assert_eq!(phrases(&dictation).len(), 1);
}

// covers: REQ-IDEM-002
#[test]
fn a_part_being_heard_is_not_heard_twice() {
    let mut dictation = start();
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    assert_eq!(hear_wishes(&steps).len(), 1);
    assert_part_already_had(&mut dictation, 100, 0, "in hand");
    let steps2 = speak(&mut dictation, 100, 1, start_of(1), SECOND);
    hear_all(&mut dictation, 200, &steps2, "normal");
    assert!(phrases(&dictation).is_empty(), "part 1 waits for part 0");
    assert_part_already_had(&mut dictation, 300, 1, "heard, waiting its turn");
    hear_all(&mut dictation, 400, &steps, "small dust");
    assert_eq!(phrases(&dictation).len(), 2);
}

// covers: REQ-IDEM-002, REQ-IDEM-004
#[test]
fn after_a_rebuild_committed_parts_are_already_had_and_old_answers_are_ignored() {
    let mut dictation = start();
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let old = hear_wishes(&steps);
    hear_all(&mut dictation, 100, &steps, "the left water");
    let steps = speak(&mut dictation, 200, 1, start_of(1), SECOND);
    let pending = hear_wishes(&steps);
    assert_eq!(pending.len(), 1);
    let (mut rebuilt, step) = Dictation::rebuild(dictation.events().to_vec(), TimeMs(300)).unwrap();
    assert_eq!(step.answer, Answer::Taken);
    assert_eq!(
        step.notes,
        vec![Note::SendAgainFrom {
            part: PartNo(1),
            offset: Samples(0)
        }]
    );
    let again = place_wishes(std::slice::from_ref(&step));
    assert_eq!(again.len(), 1, "the placement is asked again");
    assert_eq!(again[0].id.epoch, Epoch(1));
    assert_eq!(
        again[0].id.number, old[0].id.number,
        "the same number as a wish from before, another epoch"
    );
    let step = heard(&mut rebuilt, 350, old[0].id, "not this");
    assert_eq!(step.answer, Answer::Ignored(Ignored::UnknownWish));
    assert!(step.events.is_empty());
    assert_part_already_had(&mut rebuilt, 400, 0, "rebuilt");
    for wish in old.iter().chain(&pending) {
        let step = heard(&mut rebuilt, 500, wish.id, "the right water");
        assert_eq!(step.answer, Answer::Ignored(Ignored::UnknownWish));
        assert!(step.events.is_empty());
    }
    let steps = speak(&mut rebuilt, 600, 1, start_of(1), SECOND);
    let fresh = hear_wishes(&steps);
    assert_eq!(fresh.len(), 1, "the part not committed is heard");
    assert_eq!(fresh[0].id.epoch, Epoch(1));
    let step = heard(&mut rebuilt, 700, pending[0].id, "not this");
    assert_eq!(step.answer, Answer::Ignored(Ignored::UnknownWish));
    heard(&mut rebuilt, 800, fresh[0].id, "normal");
    let texts: Vec<String> = phrases(&rebuilt)
        .iter()
        .map(|phrase| phrase.text.as_str().to_owned())
        .collect();
    assert_eq!(
        texts,
        vec!["the left water".to_owned(), "normal".to_owned()]
    );
}

// covers: REQ-IDEM-004
#[test]
fn wish_ids_carry_the_number_of_the_rebuild() {
    let mut dictation = start();
    let mut seen: Vec<WishId> = Vec::new();
    for epoch in 1..=4_u32 {
        let steps = speak(&mut dictation, u64::from(epoch) * 1_000, 0, 0, SECOND);
        let wishes = hear_wishes(&steps);
        assert_eq!(wishes.len(), 1);
        assert_eq!(wishes[0].id.epoch, Epoch(epoch - 1));
        seen.push(wishes[0].id);
        let events = dictation.events().to_vec();
        let (rebuilt, step) =
            Dictation::rebuild(events, TimeMs(u64::from(epoch) * 1_000 + 500)).unwrap();
        assert_eq!(
            step.events.last().map(|event| event.kind.clone()),
            Some(EventKind::Rebuilt {
                epoch: Epoch(epoch)
            })
        );
        dictation = rebuilt;
        for old in &seen {
            let step = heard(&mut dictation, u64::from(epoch) * 1_000 + 600, *old, "left");
            assert_eq!(
                step.answer,
                Answer::Ignored(Ignored::UnknownWish),
                "{old:?}"
            );
            assert!(step.events.is_empty());
        }
    }
    assert!(
        phrases(&dictation).is_empty(),
        "no answer from before a rebuild was taken"
    );
}

// covers: REQ-IDEM-004
#[test]
fn a_placement_asked_before_a_rebuild_is_never_taken_after_it() {
    let mut dictation = start();
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let steps = hear_all(&mut dictation, 100, &steps, "the left water");
    let place = place_wishes(&steps);
    assert_eq!(place.len(), 1);
    let (mut rebuilt, _) = Dictation::rebuild(dictation.events().to_vec(), TimeMs(200)).unwrap();
    let answer = WishAnswer::Placed(place_everything(rebuilt.board()));
    let step = rebuilt.step(
        TimeMs(300),
        &Command::Result {
            wish: place[0].id,
            answer,
        },
    );
    assert_eq!(step.answer, Answer::Ignored(Ignored::UnknownWish));
    assert!(step.events.is_empty());
    assert!(rebuilt.board().items.is_empty());
}

/// The epoch-free part of the durable state.
fn same_durable(live: &Durable, rebuilt: &Durable) -> bool {
    live.board == rebuilt.board
        && live.next_commit == rebuilt.next_commit
        && live.phrases == rebuilt.phrases
        && live.owner_revision == rebuilt.owner_revision
        && live.placement_revision == rebuilt.placement_revision
        && live.stopping == rebuilt.stopping
        && live.paused == rebuilt.paused
        && live.focus == rebuilt.focus
}

// covers: REQ-IDEM-002, REQ-IDEM-003, REQ-IDEM-004
#[test]
fn rebuilt_at_every_step_nothing_committed_is_heard_or_taken_again() {
    let mut client = Client::new();
    for (index, act) in script().iter().enumerate() {
        client.play(act, 1);
        if client.dictation.is_finished() {
            break;
        }
        let label = format!("after act {index} ({act:?})");
        let events = client.dictation.events().to_vec();
        let (mut rebuilt, step) = Dictation::rebuild(events, TimeMs(client.clock)).unwrap();
        assert_eq!(step.answer, Answer::Taken, "{label}");
        assert!(
            same_durable(client.dictation.durable(), rebuilt.durable()),
            "{label}: the rebuilt state differs"
        );
        let next = rebuilt.next_commit().0;
        for part in 0..next {
            assert_part_already_had(&mut rebuilt, client.clock + 10, part, &label);
        }
        for wish in &client.wishes {
            let id = match wish {
                Wish::Hear(hear) => hear.id,
                Wish::Place(place) => place.id,
                Wish::ReadLive(live) => live.id,
                Wish::Forget(id) => *id,
            };
            let step = rebuilt.step(
                TimeMs(client.clock + 20),
                &Command::Result {
                    wish: id,
                    answer: WishAnswer::Failed(WishFailed::Error),
                },
            );
            assert_eq!(
                step.answer,
                Answer::Ignored(Ignored::UnknownWish),
                "{label}: {id:?}"
            );
            assert!(step.events.is_empty(), "{label}: an old answer made events");
        }
        let phrases_before = rebuilt.durable().phrases.clone();
        assert_eq!(
            phrases_before,
            client.dictation.durable().phrases,
            "{label}"
        );
    }
}

// covers: REQ-IDEM-002, REQ-IDEM-005
#[test]
fn a_finished_dictation_rebuilds_finished() {
    let client = once();
    let events = client.dictation.events().to_vec();
    let (mut rebuilt, step) = Dictation::rebuild(events.clone(), TimeMs(100_000)).unwrap();
    assert_eq!(
        step,
        Step::new(Answer::AlreadyHad),
        "nothing new on rebuilding"
    );
    assert_eq!(rebuilt.fault(), None);
    assert!(rebuilt.is_finished());
    assert_eq!(rebuilt.events(), events.as_slice(), "no new event");
    let tick = rebuilt.step(TimeMs(100_050), &Command::Tick);
    assert!(
        tick.events.is_empty() && tick.wishes.is_empty(),
        "time alone does nothing"
    );
    for command in [
        Command::Sound(frames(0, 0, SECOND).remove(0)),
        Command::Undo { part: None },
    ] {
        let step = rebuilt.step(TimeMs(100_100), &command);
        assert_eq!(
            step.answer,
            Answer::Refused(Refused::Finished),
            "{command:?}"
        );
        assert!(step.events.is_empty());
    }
    let (again, step) = Dictation::rebuild(events.clone(), TimeMs(200_000)).unwrap();
    assert_eq!(step.answer, Answer::AlreadyHad, "a second rebuild too");
    assert_eq!(again.events(), events.as_slice());
}

// covers: REQ-IDEM-004, REQ-IDEM-005
#[test]
fn a_placement_in_flight_at_a_crash_is_asked_again_after_the_rebuild() {
    let mut dictation = start();
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let steps = hear_all(&mut dictation, 100, &steps, "the left water");
    assert_eq!(
        place_wishes(&steps).len(),
        1,
        "placement asked before the crash"
    );
    let events = dictation.events().to_vec();
    let (mut rebuilt, step) = Dictation::rebuild(events, TimeMs(200)).unwrap();
    let mut asked = place_wishes(std::slice::from_ref(&step));
    let tick = rebuilt.step(TimeMs(20_000), &Command::Tick);
    asked.extend(place_wishes(std::slice::from_ref(&tick)));
    assert_eq!(
        asked.len(),
        1,
        "the phrase's words are placed after the rebuild"
    );
}

// covers: REQ-IDEM-003
#[test]
fn a_late_answer_changes_nothing() {
    let mut dictation = start();
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let cloud = hear_wishes(&steps)[0].clone();
    let step = dictation.step(TimeMs(cloud.until.0), &Command::Tick);
    assert!(step.failures.contains(&Failure::HearingTimedOut {
        part: PartNo(0),
        recogniser: cloud.recogniser
    }));
    assert!(step.wishes.contains(&Wish::Forget(cloud.id)));
    let local = hear_wishes(std::slice::from_ref(&step));
    assert_eq!(local.len(), 1, "the next recogniser is asked");
    let before = dictation.encoded().bytes().to_vec();
    let step = heard(
        &mut dictation,
        cloud.until.0 + 10,
        cloud.id,
        "the left water",
    );
    assert_eq!(step.answer, Answer::Ignored(Ignored::LateAnswer));
    assert!(step.events.is_empty());
    assert_eq!(dictation.encoded().bytes(), before.as_slice());
    heard(
        &mut dictation,
        cloud.until.0 + 20,
        local[0].id,
        "the right water",
    );
    let written = phrases(&dictation);
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].text.as_str(), "the right water");
    let before = dictation.encoded().bytes().to_vec();
    for wish in [cloud.id, local[0].id, local[0].id] {
        let step = heard(&mut dictation, cloud.until.0 + 30, wish, "the left water");
        assert_eq!(step.answer, Answer::Ignored(Ignored::LateAnswer));
        assert!(step.events.is_empty() && step.wishes.is_empty());
    }
    assert_eq!(dictation.encoded().bytes(), before.as_slice());
}

// covers: REQ-IDEM-003
#[test]
fn an_unknown_answer_or_one_of_the_wrong_kind_changes_nothing() {
    let mut dictation = start();
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let wish = hear_wishes(&steps)[0].id;
    let unknown = [
        WishId {
            epoch: Epoch(0),
            number: 0,
        },
        WishId {
            epoch: Epoch(0),
            number: 999,
        },
        WishId {
            epoch: Epoch(3),
            number: wish.number,
        },
    ];
    for id in unknown {
        let step = heard(&mut dictation, 100, id, "the left water");
        assert_eq!(step.answer, Answer::Ignored(Ignored::UnknownWish), "{id:?}");
        assert!(step.events.is_empty());
    }
    let wrong = dictation.step(
        TimeMs(100),
        &Command::Result {
            wish,
            answer: WishAnswer::Placed(Proposal::default()),
        },
    );
    assert_eq!(wrong.answer, Answer::Ignored(Ignored::WrongKind));
    assert_eq!(dictation.waiting(), 1, "still awaited");
    let step = heard(&mut dictation, 200, wish, "the left water");
    assert_eq!(step.answer, Answer::Taken);
    let place = place_wishes(std::slice::from_ref(&step))[0].id;
    let wrong = heard(&mut dictation, 300, place, "the left water");
    assert_eq!(wrong.answer, Answer::Ignored(Ignored::WrongKind));
    let answer = WishAnswer::Placed(place_everything(dictation.board()));
    let step = dictation.step(
        TimeMs(400),
        &Command::Result {
            wish: place,
            answer,
        },
    );
    assert_eq!(step.events.len(), 1, "the placement still counts");
    let answer = WishAnswer::Placed(place_everything(dictation.board()));
    let again = dictation.step(
        TimeMs(500),
        &Command::Result {
            wish: place,
            answer,
        },
    );
    assert_eq!(again.answer, Answer::Ignored(Ignored::LateAnswer));
    assert!(again.events.is_empty());
}

// covers: REQ-IDEM-003
#[test]
fn a_placement_after_its_time_changes_nothing() {
    let mut dictation = start();
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let steps = hear_all(&mut dictation, 100, &steps, "the left water");
    let place = place_wishes(&steps)[0].clone();
    let step = dictation.step(place.until, &Command::Tick);
    assert!(step.wishes.contains(&Wish::Forget(place.id)));
    let answer = WishAnswer::Placed(place_everything(dictation.board()));
    let before = dictation.encoded().bytes().to_vec();
    let step = dictation.step(
        TimeMs(place.until.0 + 1),
        &Command::Result {
            wish: place.id,
            answer,
        },
    );
    assert_eq!(step.answer, Answer::Ignored(Ignored::LateAnswer));
    assert_eq!(dictation.encoded().bytes(), before.as_slice());
    assert!(dictation.board().items.is_empty());
}

// Deliberate break: in crates/shruti-core/src/dictation/sound_commands.rs, let the part gate
// forget committed parts, so frames of a committed part are no longer "already had":
//   sed -i 's/if part < self.durable.next_commit || self.work.is_in_hand(part) {/if self.work
//   .is_in_hand(part) {/' crates/shruti-core/src/dictation/sound_commands.rs   (one line)
// Verified: `a_committed_part_is_never_heard_again` fails ("running: part 0", answered
// Refused(Conflict) instead of AlreadyHad), as do the rebuild, every-step and seeded tests.
