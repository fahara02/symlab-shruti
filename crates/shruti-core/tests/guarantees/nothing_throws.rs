//! Guarantee 1, Nothing throws: no command, answer, moment or setting can crash a dictation;
//! every failure is a typed result. This file sends seeded random commands of every kind with
//! absurd numbers, hostile answers and moments that go back and jump, under random settings,
//! checks random and absurd setting drafts, and checks every step with the shared observer.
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

use std::collections::BTreeMap;

use shruti_core::*;
use support::checks::Observer;
use support::rng::Rng;
use support::setup::*;

fn seeds(default: u64) -> std::ops::Range<u64> {
    if let Some(seed) = std::env::var("SHRUTI_SEED")
        .ok()
        .and_then(|value| value.parse().ok())
    {
        return seed..seed + 1;
    }
    let count = std::env::var("SHRUTI_THROW_SEEDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default);
    0..count
}

/// Valid settings drawn at random around `draft()`: every limit small, so that the fuzzer runs
/// into each of them.
fn random_settings(rng: &mut Rng, label: &str) -> Settings {
    let mut draft = draft();
    draft.sample_rate_hz = *rng.pick(&[8_000, 16_000, 22_050, 44_100, 48_000]);
    draft.keeps_sound = rng.chance(300);
    draft.second_hearing = rng.chance(400);
    draft.live_words = rng.chance(500);
    draft.placement = rng.chance(850);
    draft.low_confidence_permille = rng.below(1_001);
    if rng.chance(200) {
        draft.language = "bn".to_owned();
    }
    let limits = &mut draft.limits;
    limits.sound_block_ms = rng.between(10, 300);
    limits.part_ms_max = rng.between(limits.sound_block_ms.max(500), 4_000);
    let least = (limits.part_ms_max + limits.sound_block_ms).max(1_000);
    limits.kept_sound_ms_max = rng.between(least, 10_000);
    limits.part_budget_ms = rng.between(500, 30_000);
    limits.part_wait_ms = rng.between(0, 3_000);
    limits.live_first_ms = rng.between(100, 3_000);
    limits.live_every_ms = rng.between(100, 2_000);
    limits.live_budget_ms = rng.between(100, 5_000);
    limits.place_budget_ms = rng.between(100, 15_000);
    limits.open_parts_max = rng.between(1, 20);
    limits.parallel_hearings_max = rng.between(1, 8);
    limits.parts_max = rng.between(1, 300);
    limits.answer_chars_max = rng.between(16, 400);
    limits.words_per_second_max = rng.between(1, 10);
    limits.words_extra_max = rng.between(0, 10);
    limits.part_words_max = rng.between(1, 60);
    limits.items_max = rng.between(1, 20);
    limits.item_spans_max = rng.between(1, 8);
    limits.questions_max = rng.between(0, 6);
    limits.part_gaps_max = rng.between(1, 8);
    let reserve = limits.open_parts_max * 2 + limits.questions_max + 4;
    limits.events_max = rng.between(reserve + 1, 3_000);
    let count = rng.between(1, 4);
    draft.recognisers = (0..count)
        .map(|index| {
            let mut recogniser = RecogniserDraft::new(&format!("r{index}"));
            recogniser.fallback = rng.chance(300);
            if rng.chance(500) {
                recogniser.answer_budget_ms = Some(rng.between(100, 10_000));
            }
            recogniser.languages = match rng.below(4) {
                0 => vec!["en".to_owned()],
                1 => vec!["bn".to_owned()],
                _ => Vec::new(),
            };
            recogniser
        })
        .collect();
    Settings::check(&draft).unwrap_or_else(|problems| panic!("{label}: {problems:?}"))
}

/// Code points from many scripts and kinds; Cyrillic is left out, because the shared observer
/// uses it to mark text that must never become a phrase.
const POOL: [char; 30] = [
    'a',
    'Z',
    '7',
    ' ',
    ' ',
    '\t',
    '\n',
    '\r',
    '\u{0}',
    '\u{7}',
    '\u{1b}',
    '\u{7f}',
    '\u{85}',
    'é',
    'ß',
    'α',
    'ب',
    'क',
    'ব',
    'া',
    '中',
    '\u{200b}',
    '\u{202e}',
    '\u{301}',
    '\u{feff}',
    '😀',
    '\u{fffd}',
    '\u{10ffff}',
    '.',
    '-',
];

const WORDS: [&str; 12] = [
    "the", "left", "right", "no", "not", "12", "small", "normal", "seen", "listed", "na", "-",
];

/// Text of every kind: plain words, random code points, huge, empty.
fn random_text(rng: &mut Rng, chars_max: u64) -> String {
    match rng.below(10) {
        0 => String::new(),
        1 => (0..rng.between(1, 40)).map(|_| *rng.pick(&POOL)).collect(),
        2 => "left ".repeat(rng.between(1, chars_max as usize as u64 / 4 + 20) as usize),
        3 => "x".repeat(chars_max as usize + rng.between(0, 3) as usize),
        4 => "ডান বাম না".to_owned(),
        _ => {
            let count = rng.between(0, 8);
            (0..count)
                .map(|_| *rng.pick(&WORDS))
                .collect::<Vec<_>>()
                .join(" ")
        }
    }
}

/// The fuzzer's view of one dictation.
struct Fuzz {
    rng: Rng,
    label: String,
    dictation: Dictation,
    observer: Observer,
    now: u64,
    wishes: Vec<Wish>,
    sent: BTreeMap<u32, u64>,
    steps: u64,
    faults_seen: BTreeMap<&'static str, u64>,
    last: String,
    due: Vec<Wish>,
}

impl Fuzz {
    fn new(seed: u64, round: u32) -> Fuzz {
        let mut rng = Rng::new(seed.wrapping_mul(1_000).wrapping_add(u64::from(round)));
        let label = format!("seed {seed} round {round}");
        let settings = random_settings(&mut rng, &label);
        let (dictation, step) = Dictation::start(settings, TimeMs(0));
        let mut observer = Observer::new(label.clone());
        observer.see(&dictation, &step, true);
        Fuzz {
            rng,
            label,
            dictation,
            observer,
            now: 0,
            wishes: Vec::new(),
            sent: BTreeMap::new(),
            steps: 0,
            faults_seen: BTreeMap::new(),
            last: String::new(),
            due: Vec::new(),
        }
    }

    fn limits(&self) -> LimitsDraft {
        self.dictation.settings().limits().clone()
    }

    fn part_samples_max(&self) -> u64 {
        let settings = self.dictation.settings();
        settings
            .sample_rate()
            .samples_in(DurationMs(settings.limits().part_ms_max))
            .0
    }

    /// A part number: mostly near the next to commit, sometimes anything.
    fn part(&mut self) -> u32 {
        let next = self.dictation.next_commit().0;
        let open = self.limits().open_parts_max as u32;
        match self.rng.below(20) {
            0 => u32::MAX - self.rng.below(3) as u32,
            1 => self.rng.next() as u32,
            2 => next.saturating_sub(self.rng.between(1, 3) as u32),
            _ => next + self.rng.below(u64::from(open) + 2) as u32,
        }
    }

    fn part_start(&mut self, part: u32) -> u64 {
        match self.rng.below(25) {
            0 => u64::MAX - self.rng.below(5_000),
            1 => self.rng.next(),
            2 => 0,
            _ => u64::from(part) * 400_000,
        }
    }

    fn frame(&mut self) -> Command {
        let part = self.part();
        let part_start = self.part_start(part);
        let max = self.part_samples_max();
        let expected = self.sent.get(&part).copied().unwrap_or(0);
        let offset = match self.rng.below(12) {
            0 => u64::MAX - self.rng.below(2_000),
            1 => self.rng.next(),
            2 => self.rng.below(max + 10),
            3 => expected + self.rng.between(1, 3_000),
            4 => expected.saturating_sub(self.rng.below(2_000)),
            _ => expected,
        };
        let length = match self.rng.below(40) {
            0 => 0,
            1 => (max + self.rng.below(3)) as usize,
            2 => (max.saturating_sub(offset)) as usize % 200_000,
            _ => self.rng.between(1, 2 * FRAME as u64) as usize,
        };
        let end = offset.saturating_add(length as u64);
        if offset == expected {
            self.sent.insert(part, end);
        }
        let mut pcm = tone(length, part as i16);
        if self.rng.chance(100) {
            pcm.iter_mut().for_each(|sample| *sample = i16::MIN);
        }
        Command::Sound(Frame {
            part: PartNo(part),
            part_start: SampleOffset(part_start),
            offset: Samples(offset),
            pcm,
        })
    }

    fn cut(&mut self) -> Command {
        let part = self.part();
        let part_start = self.part_start(part);
        let sent = self.sent.get(&part).copied().unwrap_or(0);
        let length = match self.rng.below(10) {
            0 => u64::MAX,
            1 => self.rng.next(),
            2 => 0,
            3 => sent + self.rng.below(5_000),
            4 => sent.saturating_sub(self.rng.below(5_000)),
            _ => sent,
        };
        Command::Cut {
            part: PartNo(part),
            part_start: SampleOffset(part_start),
            length: Samples(length),
            voiced: true,
        }
    }

    fn field(&mut self) -> FieldId {
        let names = [
            "notes", "summary", "rows", "name", "amount", "", "nope", "NOTES",
        ];
        FieldId((*self.rng.pick(&names)).to_owned())
    }

    fn row(&mut self) -> u32 {
        match self.rng.below(6) {
            0 => u32::MAX,
            1 => self.rng.next() as u32,
            2 | 3 => 0,
            _ => self.rng.between(1, 3) as u32,
        }
    }

    fn item_id(&mut self) -> ItemId {
        let ids: Vec<ItemId> = self.dictation.board().items.iter().map(|i| i.id).collect();
        if !ids.is_empty() && self.rng.chance(700) {
            return *self.rng.pick(&ids);
        }
        ItemId(match self.rng.below(3) {
            0 => u64::MAX,
            1 => self.rng.below(10),
            _ => self.rng.next(),
        })
    }

    fn span(&mut self) -> Span {
        let sources: Vec<(Source, u32)> = self
            .dictation
            .board()
            .sources
            .iter()
            .map(|(source, text)| (*source, text.len()))
            .collect();
        let (source, length) = if !sources.is_empty() && self.rng.chance(800) {
            *self.rng.pick(&sources)
        } else if self.rng.chance(500) {
            (Source::Part(PartNo(self.rng.next() as u32)), 3)
        } else {
            (Source::Amendment(AmendmentNo(self.rng.next() as u32)), 3)
        };
        let start = match self.rng.below(8) {
            0 => u32::MAX,
            1 => self.rng.next() as u32,
            _ => self.rng.below(u64::from(length) + 2) as u32,
        };
        let end = match self.rng.below(8) {
            0 => u32::MAX,
            1 => start.saturating_sub(1),
            2 => start,
            _ => start.saturating_add(self.rng.between(1, u64::from(length) + 1) as u32),
        };
        Span {
            source,
            words: WordRange { start, end },
        }
    }

    fn proposal(&mut self) -> Proposal {
        if self.rng.chance(450) {
            return place_everything(self.dictation.board());
        }
        let count = match self.rng.below(30) {
            0 => self.limits().items_max as usize + 1,
            _ => self.rng.below(5) as usize,
        };
        let items = (0..count)
            .map(|_| {
                let spans = match self.rng.below(30) {
                    0 => vec![self.span(); self.limits().item_spans_max as usize + 1],
                    _ => (0..self.rng.below(4)).map(|_| self.span()).collect(),
                };
                let place = if self.rng.chance(200) {
                    Place::NotPlaced
                } else {
                    Place::Field {
                        field: self.field(),
                        row: self.row(),
                    }
                };
                ProposedItem {
                    keep: if self.rng.chance(300) {
                        Some(self.item_id())
                    } else {
                        None
                    },
                    place,
                    certainty: if self.rng.chance(500) {
                        Certainty::Certain
                    } else {
                        Certainty::ToConfirm
                    },
                    spans,
                }
            })
            .collect();
        Proposal {
            forms: Vec::new(),
            items,
        }
    }

    /// An answer: mostly of the kind the wish asks for, sometimes any kind.
    fn answer_for(&mut self, wish: Option<&Wish>) -> WishAnswer {
        let chars = self.limits().answer_chars_max;
        let failed = [
            WishFailed::Error,
            WishFailed::Refused,
            WishFailed::Unavailable,
        ];
        let kind = match wish {
            _ if self.rng.chance(150) => self.rng.below(4),
            Some(Wish::Hear(_)) => 0,
            Some(Wish::ReadLive(_)) => 1,
            Some(Wish::Place(_)) => 2,
            Some(Wish::Forget(_)) | None => self.rng.below(4),
        };
        match kind {
            _ if self.rng.chance(120) => WishAnswer::Failed(*self.rng.pick(&failed)),
            0 => WishAnswer::Heard {
                text: Spoken::new(random_text(&mut self.rng, chars)),
                confidence: if self.rng.chance(500) {
                    Permille::new(self.rng.below(1_001) as u16)
                } else {
                    None
                },
                provisional: false,
            },
            1 => WishAnswer::Live {
                text: Spoken::new(random_text(&mut self.rng, chars)),
            },
            2 => WishAnswer::Placed(self.proposal()),
            _ => WishAnswer::Failed(*self.rng.pick(&failed)),
        }
    }

    fn wish_id(&mut self) -> (WishId, Option<Wish>) {
        if !self.wishes.is_empty() && self.rng.chance(750) {
            let wish = self.rng.pick(&self.wishes).clone();
            let id = match &wish {
                Wish::Hear(hear) => hear.id,
                Wish::ReadLive(live) => live.id,
                Wish::Place(place) => place.id,
                Wish::Forget(id) => *id,
            };
            return (id, Some(wish));
        }
        let epoch = self.dictation.durable().epoch.0;
        let epoch = match self.rng.below(5) {
            0 => epoch + 1,
            1 => u32::MAX,
            2 => epoch.saturating_sub(1),
            _ => epoch,
        };
        let number = match self.rng.below(5) {
            0 => 0,
            1 => u64::MAX,
            2 => self.rng.next(),
            _ => self.rng.below(200),
        };
        (
            WishId {
                epoch: Epoch(epoch),
                number,
            },
            None,
        )
    }

    fn reply(&mut self) -> Reply {
        match self.rng.below(5) {
            0 => Reply::Choose(self.rng.below(3) as u32),
            1 => Reply::Choose(u32::MAX),
            2 => Reply::Typed(Spoken::new(random_text(&mut self.rng, 100))),
            _ => Reply::Dismiss,
        }
    }

    fn question(&mut self) -> QuestionId {
        let open: Vec<QuestionId> = self.dictation.board().questions.keys().copied().collect();
        if !open.is_empty() && self.rng.chance(700) {
            return *self.rng.pick(&open);
        }
        QuestionId(match self.rng.below(3) {
            0 => u32::MAX,
            _ => self.rng.below(10) as u32,
        })
    }

    fn command(&mut self) -> Command {
        match self.rng.below(100) {
            0..=29 => self.frame(),
            30..=37 => self.cut(),
            38..=40 => Command::Discard {
                part: PartNo(self.part()),
            },
            41 | 42 => Command::Pause,
            43..=45 => Command::Unpause,
            46 | 47 => Command::Language {
                code: (*self.rng.pick(&["en", "bn", "", "xx", "EN", "\u{0}", "ক"])).to_owned(),
            },
            48..=50 => Command::Focus(Focus {
                field: if self.rng.chance(800) {
                    Some(self.field())
                } else {
                    None
                },
                row: self.row(),
                only: self.rng.chance(500),
            }),
            51..=53 => Command::Undo {
                part: if self.rng.chance(500) {
                    None
                } else {
                    Some(PartNo(self.part()))
                },
            },
            54..=56 => Command::Answer {
                question: self.question(),
                reply: self.reply(),
            },
            57..=59 => Command::Edited {
                items: (0..self.rng.below(4)).map(|_| self.item_id()).collect(),
            },
            60 if self.rng.chance(250) => Command::Stop {
                next_part: PartNo(self.part()),
            },
            61..=70 => Command::Tick,
            _ => {
                let (wish, known) = self.wish_id();
                Command::Result {
                    wish,
                    answer: self.answer_for(known.as_ref()),
                }
            }
        }
    }

    fn moment(&mut self) -> u64 {
        self.now = match self.rng.below(100) {
            0..=69 => self.now + self.rng.below(300),
            70..=79 => self.now,
            80..=89 => self.now.saturating_sub(self.rng.below(5_000)),
            90..=98 => self.now + self.rng.between(1_000, 30_000),
            _ => self.now + 3_600_000,
        };
        self.now
    }

    /// One random step, checked; `deep` also rebuilds from the events.
    fn step(&mut self, deep: bool) {
        if self.rng.chance(4) {
            return self.rebuild();
        }
        let command = if !self.due.is_empty() && self.rng.chance(350) {
            self.helpful_answer()
        } else {
            self.command()
        };
        let at = self.moment();
        self.last = format!(
            "{command:?} at {at}, finished {}",
            self.dictation.is_finished()
        );
        let step = self.dictation.step(TimeMs(at), &command);
        self.see(&step, deep);
    }

    /// A proper answer to a wish the dictation made, so that phrases, placements and questions
    /// pile up among the random commands.
    fn helpful_answer(&mut self) -> Command {
        let index = self.rng.below(self.due.len() as u64) as usize;
        let wish = self.due.remove(index);
        let words = |rng: &mut Rng| {
            let count = rng.between(1, 3);
            (0..count)
                .map(|_| *rng.pick(&WORDS))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let (id, answer) = match wish {
            Wish::Hear(hear) => (
                hear.id,
                WishAnswer::Heard {
                    text: Spoken::new(words(&mut self.rng)),
                    confidence: None,
                    provisional: false,
                },
            ),
            Wish::ReadLive(live) => (
                live.id,
                WishAnswer::Live {
                    text: Spoken::new(words(&mut self.rng)),
                },
            ),
            Wish::Place(place) => (
                place.id,
                WishAnswer::Placed(place_everything(self.dictation.board())),
            ),
            Wish::Forget(_) => return Command::Tick,
        };
        Command::Result { wish: id, answer }
    }

    /// Rebuilds the dictation from its events, as after a crash.
    fn rebuild(&mut self) {
        let events = self.dictation.events().to_vec();
        let at = self.moment();
        let (dictation, step) = Dictation::rebuild(events, TimeMs(at))
            .unwrap_or_else(|fault| panic!("{}: rebuild {fault:?}", self.label));
        self.dictation = dictation;
        self.sent.clear();
        self.due.clear();
        self.see(&step, true);
    }

    fn see(&mut self, step: &Step, deep: bool) {
        self.steps += 1;
        let label = &self.label;
        assert!(
            !matches!(step.answer, Answer::Fault(_)),
            "{label}, step {}: {:?} after {}",
            self.steps,
            step.answer,
            self.last
        );
        self.observer.see(&self.dictation, step, deep);
        let name = match step.answer {
            Answer::Taken => "taken",
            Answer::AlreadyHad => "already had",
            Answer::Ignored(_) => "ignored",
            Answer::Refused(_) => "refused",
            Answer::Fault(_) => "fault",
        };
        *self.faults_seen.entry(name).or_insert(0) += 1;
        for failure in &step.failures {
            let name = match failure {
                Failure::HearingFailed { .. } => "hearing failed",
                Failure::AnswerRefused { .. } => "answer refused",
                Failure::HearingTimedOut { .. } => "hearing timed out",
                Failure::LiveFailed { .. } => "live failed",
                Failure::PlacementRefused { .. } => "placement refused",
                Failure::PlacementFailed { .. } => "placement failed",
                Failure::WordsNotCovered { .. } => "words not covered",
            };
            *self.faults_seen.entry(name).or_insert(0) += 1;
        }
        for event in &step.events {
            if matches!(event.kind, EventKind::Phrase(_)) {
                *self.faults_seen.entry("phrase").or_insert(0) += 1;
            }
        }
        self.wishes.extend(step.wishes.iter().cloned());
        let forgotten: Vec<WishId> = step
            .wishes
            .iter()
            .filter_map(|wish| {
                if let Wish::Forget(id) = wish {
                    Some(*id)
                } else {
                    None
                }
            })
            .collect();
        self.due.retain(|wish| match wish {
            Wish::Hear(hear) => !forgotten.contains(&hear.id),
            Wish::ReadLive(live) => !forgotten.contains(&live.id),
            Wish::Place(place) => !forgotten.contains(&place.id),
            Wish::Forget(_) => false,
        });
        self.due.extend(
            step.wishes
                .iter()
                .filter(|wish| !matches!(wish, Wish::Forget(_)))
                .cloned(),
        );
        if self.wishes.len() > 64 {
            self.wishes.drain(..self.wishes.len() - 64);
        }
    }
}

// covers: REQ-THROW-001, REQ-THROW-003
#[test]
fn random_commands_answers_and_moments_never_make_a_step_fault() {
    let mut seen: BTreeMap<&'static str, u64> = BTreeMap::new();
    let mut steps = 0;
    for seed in seeds(48) {
        for round in 0..3 {
            let mut fuzz = Fuzz::new(seed, round);
            for index in 0..1_500 {
                fuzz.step(index % 50 == 0);
                if fuzz.dictation.is_finished() {
                    break;
                }
            }
            fuzz.step(true);
            steps += fuzz.steps;
            for (name, count) in fuzz.faults_seen {
                *seen.entry(name).or_insert(0) += count;
            }
        }
    }
    if seeds(48).count() > 1 {
        assert!(steps > 60_000, "only {steps} steps: {seen:?}");
        let wanted = [
            "taken",
            "already had",
            "ignored",
            "refused",
            "phrase",
            "hearing failed",
            "answer refused",
            "hearing timed out",
            "placement refused",
            "placement failed",
        ];
        for name in wanted {
            assert!(
                seen.contains_key(name),
                "the fuzzer never reached {name}: {seen:?}"
            );
        }
    }
}

// covers: REQ-THROW-001
#[test]
fn a_whole_dictation_with_hostile_answers_finishes_without_a_fault() {
    for seed in seeds(48) {
        let mut fuzz = Fuzz::new(seed, 9);
        for index in 0..300 {
            fuzz.step(index % 25 == 0);
        }
        let next = fuzz.dictation.next_commit().0;
        let stop = Command::Stop {
            next_part: PartNo(next + 30),
        };
        let at = fuzz.moment();
        let step = fuzz.dictation.step(TimeMs(at), &stop);
        fuzz.see(&step, true);
        for _ in 0..2_000 {
            if fuzz.dictation.is_finished() {
                break;
            }
            let command = if fuzz.rng.chance(500) {
                Command::Tick
            } else {
                let (wish, known) = fuzz.wish_id();
                Command::Result {
                    wish,
                    answer: fuzz.answer_for(known.as_ref()),
                }
            };
            fuzz.now += fuzz.rng.below(2_000);
            let step = fuzz.dictation.step(TimeMs(fuzz.now), &command);
            fuzz.see(&step, false);
        }
        let step = fuzz.dictation.step(TimeMs(fuzz.now), &Command::Tick);
        fuzz.see(&step, true);
    }
}

// covers: REQ-THROW-001
#[test]
fn the_edges_of_every_number_are_typed_answers() {
    let (mut dictation, step) = start_with(|draft| draft.live_words = false);
    let mut observer = Observer::new("edges".to_owned());
    observer.see(&dictation, &step, true);
    let frame = |part: u32, start: u64, offset: u64, length: usize| {
        Command::Sound(Frame {
            part: PartNo(part),
            part_start: SampleOffset(start),
            offset: Samples(offset),
            pcm: tone(length, 1),
        })
    };
    let cases = [
        (frame(u32::MAX, 0, 0, 1_600), "over parts_max"),
        (frame(0, 0, u64::MAX, 1_600), "past the longest part"),
        (
            frame(0, 0, u64::MAX - 1_599, 1_600),
            "ends at the end of the numbers",
        ),
        (frame(0, 0, 0, 0), "empty"),
        (frame(0, 0, 0, 480_001), "longer than a part may be"),
        (
            Command::Cut {
                part: PartNo(0),
                part_start: SampleOffset(0),
                length: Samples(u64::MAX),
                voiced: true,
            },
            "an endless cut",
        ),
        (
            frame(0, u64::MAX, 0, 1_600),
            "a part at the end of the clock",
        ),
        (
            Command::Cut {
                part: PartNo(0),
                part_start: SampleOffset(u64::MAX),
                length: Samples(1_600),
                voiced: true,
            },
            "cut at the end of the clock",
        ),
        (frame(1, 0, 0, 1_600), "a part before the last end"),
        (
            Command::Stop {
                next_part: PartNo(u32::MAX),
            },
            "a stop at the last part number",
        ),
        (
            Command::Undo {
                part: Some(PartNo(u32::MAX)),
            },
            "undo of a part never seen",
        ),
        (
            Command::Answer {
                question: QuestionId(u32::MAX),
                reply: Reply::Choose(u32::MAX),
            },
            "an answer to no question",
        ),
        (
            Command::Edited {
                items: vec![ItemId(u64::MAX); 10_000],
            },
            "edits of items that do not exist",
        ),
        (
            Command::Language {
                code: "e".repeat(100_000),
            },
            "a huge language code",
        ),
        (
            Command::Focus(Focus {
                field: Some(FieldId("\u{0}".repeat(10_000))),
                row: u32::MAX,
                only: true,
            }),
            "a huge field",
        ),
        (
            Command::Result {
                wish: WishId {
                    epoch: Epoch(u32::MAX),
                    number: u64::MAX,
                },
                answer: WishAnswer::Failed(WishFailed::Error),
            },
            "an answer to a wish from the far future",
        ),
    ];
    for (command, what) in cases {
        let step = dictation.step(TimeMs(100), &command);
        observer.see(&dictation, &step, true);
        assert!(
            !matches!(step.answer, Answer::Fault(_)),
            "{what}: {:?}",
            step.answer
        );
    }
    let cut = Command::Cut {
        part: PartNo(0),
        part_start: SampleOffset(u64::MAX),
        length: Samples(1_600),
        voiced: true,
    };
    let step = dictation.step(TimeMs(u64::MAX), &cut);
    observer.see(&dictation, &step, true);
    for _ in 0..10 {
        let step = dictation.step(TimeMs(u64::MAX), &Command::Tick);
        observer.see(&dictation, &step, true);
    }
}

// covers: REQ-THROW-001
#[test]
fn a_part_at_the_end_of_the_sound_clock_is_heard_without_a_fault() {
    let (mut dictation, step) = start_with(|draft| draft.live_words = false);
    let mut observer = Observer::new("end of the clock".to_owned());
    observer.see(&dictation, &step, true);
    let start = u64::MAX - 100;
    let mut steps = Vec::new();
    for frame in frames(0, start, 1_600) {
        steps.push(dictation.step(TimeMs(10), &Command::Sound(frame)));
    }
    let cut = Command::Cut {
        part: PartNo(0),
        part_start: SampleOffset(start),
        length: Samples(1_600),
        voiced: true,
    };
    steps.push(dictation.step(TimeMs(10), &cut));
    for step in &steps {
        observer.see(&dictation, step, true);
    }
    let wishes = hear_wishes(&steps);
    assert_eq!(wishes.len(), 1);
    let step = heard(&mut dictation, 20, wishes[0].id, "the left");
    observer.see(&dictation, &step, true);
    assert_eq!(phrases(&dictation).len(), 1);
    for frame in frames(1, u64::MAX, 1_600) {
        let step = dictation.step(TimeMs(30), &Command::Sound(frame));
        observer.see(&dictation, &step, true);
    }
}

/// A random draft: every number anywhere in or out of its range, names empty, huge or
/// repeated, lists too long, references to nothing.
fn random_draft(rng: &mut Rng) -> SettingsDraft {
    if rng.chance(300) {
        let mut near = draft();
        near.limits.part_wait_ms = rng.below(70_000);
        near.second_hearing = rng.chance(500);
        near.layout = random_layout(rng);
        return near;
    }
    let number = |rng: &mut Rng, bound: defaults::Bound| match rng.below(8) {
        0 => 0,
        1 => u64::MAX,
        2 => bound.min.saturating_sub(1),
        3 => bound.max.saturating_add(1),
        4 => rng.next(),
        _ => rng.between(bound.min, bound.max),
    };
    let name = |rng: &mut Rng| match rng.below(8) {
        0 => String::new(),
        1 => "n".repeat(rng.between(100, 2_000) as usize),
        2 => "\u{0}".to_owned(),
        3 => "en".to_owned(),
        4 => "bn".to_owned(),
        _ => format!("x{}", rng.below(6)),
    };
    let mut draft = SettingsDraft {
        sample_rate_hz: number(rng, defaults::SAMPLE_RATE_HZ),
        keeps_sound: rng.chance(500),
        language: name(rng),
        second_hearing: rng.chance(500),
        live_words: rng.chance(500),
        placement: rng.chance(500),
        low_confidence_permille: number(rng, defaults::LOW_CONFIDENCE_PERMILLE),
        ..SettingsDraft::default()
    };
    let limits = &mut draft.limits;
    limits.kept_sound_ms_max = number(rng, defaults::KEPT_SOUND_MS_MAX);
    limits.part_ms_max = number(rng, defaults::PART_MS_MAX);
    limits.part_budget_ms = number(rng, defaults::PART_BUDGET_MS);
    limits.part_wait_ms = number(rng, defaults::PART_WAIT_MS);
    limits.live_first_ms = number(rng, defaults::LIVE_FIRST_MS);
    limits.live_every_ms = number(rng, defaults::LIVE_EVERY_MS);
    limits.live_budget_ms = number(rng, defaults::LIVE_BUDGET_MS);
    limits.place_budget_ms = number(rng, defaults::PLACE_BUDGET_MS);
    limits.open_parts_max = number(rng, defaults::OPEN_PARTS_MAX);
    limits.parallel_hearings_max = number(rng, defaults::PARALLEL_HEARINGS_MAX);
    limits.parts_max = number(rng, defaults::PARTS_MAX);
    limits.answer_chars_max = number(rng, defaults::ANSWER_CHARS_MAX);
    limits.words_per_second_max = number(rng, defaults::WORDS_PER_SECOND_MAX);
    limits.words_extra_max = number(rng, defaults::WORDS_EXTRA_MAX);
    limits.part_words_max = number(rng, defaults::PART_WORDS_MAX);
    limits.items_max = number(rng, defaults::ITEMS_MAX);
    limits.item_spans_max = number(rng, defaults::ITEM_SPANS_MAX);
    limits.questions_max = number(rng, defaults::QUESTIONS_MAX);
    limits.events_max = number(rng, defaults::EVENTS_MAX);
    limits.part_gaps_max = number(rng, defaults::PART_GAPS_MAX);
    limits.sound_block_ms = number(rng, defaults::SOUND_BLOCK_MS);
    let scripts = [Script::Latin, Script::Bengali, Script::Han, Script::Other];
    for _ in 0..sometimes(rng, 50, 40, 4) {
        let picked: Vec<Script> = (0..rng.below(3)).map(|_| *rng.pick(&scripts)).collect();
        let mut language = LanguageDraft::new(&name(rng), &picked);
        language.words = (0..sometimes(rng, 100, 150, 5))
            .map(|_| name(rng))
            .collect();
        language.decisive = (0..sometimes(rng, 100, 150, 5))
            .map(|_| name(rng))
            .collect();
        language.digits_are_decisive = rng.chance(500);
        language.foreign_share_permille = rng.next() as u16;
        draft.languages.push(language);
    }
    for _ in 0..sometimes(rng, 50, 20, 4) {
        let mut recogniser = RecogniserDraft::new(&name(rng));
        recogniser.languages = (0..rng.below(3)).map(|_| name(rng)).collect();
        recogniser.answer_budget_ms = if rng.chance(500) {
            Some(number(rng, defaults::ANSWER_BUDGET_MS))
        } else {
            None
        };
        recogniser.fallback = rng.chance(500);
        draft.recognisers.push(recogniser);
    }
    draft.layout = random_layout(rng);
    draft
}

/// Mostly below `usually`, with a chance of `per_mille` below `rarely`.
fn sometimes(rng: &mut Rng, per_mille: u64, rarely: u64, usually: u64) -> u64 {
    let bound = if rng.chance(per_mille) {
        rarely
    } else {
        usually
    };
    rng.below(bound)
}

fn random_layout(rng: &mut Rng) -> LayoutDraft {
    let ids = |rng: &mut Rng| match rng.below(6) {
        0 => String::new(),
        1 => "f".repeat(rng.between(100, 300) as usize),
        _ => format!("f{}", rng.below(12)),
    };
    let mut fields = Vec::new();
    for _ in 0..sometimes(rng, 30, 700, 6) {
        let mut field = FieldDraft::plain(&ids(rng));
        for _ in 0..rng.below(3) {
            let mut inner = FieldDraft::plain(&ids(rng));
            if rng.chance(200) {
                inner.fields.push(FieldDraft::plain(&ids(rng)));
            }
            field.fields.push(inner);
        }
        fields.push(field);
    }
    LayoutDraft { fields }
}

/// The problems the check must report for a draft, found here without the core.
fn expected_problems(draft: &SettingsDraft) -> Vec<SettingsProblem> {
    let limits = &draft.limits;
    let mut expected = Vec::new();
    let mut out_of_range = |bound: defaults::Bound, value: u64| {
        if !bound.allows(value) {
            expected.push(SettingsProblem::OutOfRange {
                name: bound.name,
                value,
            });
        }
    };
    out_of_range(defaults::SAMPLE_RATE_HZ, draft.sample_rate_hz);
    out_of_range(
        defaults::LOW_CONFIDENCE_PERMILLE,
        draft.low_confidence_permille,
    );
    out_of_range(defaults::KEPT_SOUND_MS_MAX, limits.kept_sound_ms_max);
    out_of_range(defaults::PART_MS_MAX, limits.part_ms_max);
    out_of_range(defaults::PART_BUDGET_MS, limits.part_budget_ms);
    out_of_range(defaults::PART_WAIT_MS, limits.part_wait_ms);
    out_of_range(defaults::OPEN_PARTS_MAX, limits.open_parts_max);
    out_of_range(defaults::PARTS_MAX, limits.parts_max);
    out_of_range(defaults::EVENTS_MAX, limits.events_max);
    out_of_range(defaults::SOUND_BLOCK_MS, limits.sound_block_ms);
    if draft.recognisers.is_empty() {
        expected.push(SettingsProblem::Missing {
            what: "a recogniser",
        });
    }
    if limits.part_ms_max.saturating_add(limits.sound_block_ms) > limits.kept_sound_ms_max {
        expected.push(SettingsProblem::Inconsistent {
            rule: "part_ms_max + sound_block_ms <= kept_sound_ms_max",
        });
    }
    let reserve = limits
        .open_parts_max
        .saturating_mul(2)
        .saturating_add(limits.questions_max)
        .saturating_add(4);
    if limits.events_max <= reserve {
        expected.push(SettingsProblem::Inconsistent {
            rule: "events_max > open_parts_max * 2 + questions_max + 4",
        });
    }
    if !draft
        .languages
        .iter()
        .any(|language| language.code == draft.language)
    {
        expected.push(SettingsProblem::Unknown {
            what: "starting language",
            position: 0,
        });
    }
    expected
}

// covers: REQ-THROW-002
#[test]
fn random_setting_drafts_are_checked_without_panicking_and_every_problem_is_listed() {
    let mut accepted = 0;
    for seed in seeds(3_000) {
        let mut rng = Rng::new(seed);
        let draft = random_draft(&mut rng);
        let expected = expected_problems(&draft);
        match Settings::check(&draft) {
            Ok(settings) => {
                assert!(
                    expected.is_empty(),
                    "seed {seed}: accepted with {expected:?}"
                );
                accepted += 1;
                let (mut dictation, step) = Dictation::start(settings, TimeMs(0));
                assert!(!matches!(step.answer, Answer::Fault(_)));
                for frame in frames(0, 0, 4 * FRAME) {
                    let step = dictation.step(TimeMs(10), &Command::Sound(frame));
                    assert!(!matches!(step.answer, Answer::Fault(_)), "seed {seed}");
                }
            }
            Err(problems) => {
                assert!(
                    !problems.is_empty(),
                    "seed {seed}: refused without a problem"
                );
                for problem in expected {
                    assert!(
                        problems.contains(&problem),
                        "seed {seed}: {problem:?} not among {problems:?}"
                    );
                }
            }
        }
    }
    if seeds(3_000).count() > 100 {
        assert!(accepted > 0, "some random drafts are valid");
    }
}

// covers: REQ-THROW-002
#[test]
fn a_draft_with_many_problems_reports_them_all_at_once() {
    let mut draft = draft();
    draft.sample_rate_hz = 7;
    draft.limits.events_max = u64::MAX;
    draft.limits.part_ms_max = 120_000;
    draft.limits.kept_sound_ms_max = 1_000;
    draft.language = "zz".to_owned();
    draft.languages[1].code = "en".to_owned();
    draft.languages[0].scripts.clear();
    draft.languages[0].words = vec!["w".to_owned(); 101];
    draft.recognisers[1].name = draft.recognisers[0].name.clone();
    draft.recognisers[0].languages = vec!["qq".to_owned()];
    draft.recognisers[0].answer_budget_ms = Some(0);
    draft.layout.fields.push(FieldDraft::plain("notes"));
    draft.layout.fields.push(FieldDraft::plain(""));
    draft.layout.fields[2].fields[0]
        .fields
        .push(FieldDraft::plain("deep"));
    let problems = Settings::check(&draft).unwrap_err();
    let expected = [
        SettingsProblem::OutOfRange {
            name: "sample_rate_hz",
            value: 7,
        },
        SettingsProblem::OutOfRange {
            name: "events_max",
            value: u64::MAX,
        },
        SettingsProblem::Inconsistent {
            rule: "part_ms_max + sound_block_ms <= kept_sound_ms_max",
        },
        SettingsProblem::Unknown {
            what: "starting language",
            position: 0,
        },
        SettingsProblem::Duplicate {
            what: "language code",
            position: 1,
        },
        SettingsProblem::Missing {
            what: "scripts of a language",
        },
        SettingsProblem::TooMany {
            what: "word list",
            max: 100,
        },
        SettingsProblem::Duplicate {
            what: "recogniser name",
            position: 1,
        },
        SettingsProblem::Unknown {
            what: "language of a recogniser",
            position: 0,
        },
        SettingsProblem::OutOfRange {
            name: "answer_budget_ms",
            value: 0,
        },
        SettingsProblem::BadName { what: "field id" },
    ];
    for problem in expected {
        assert!(
            problems.contains(&problem),
            "{problem:?} not among {problems:?}"
        );
    }
    assert!(
        problems.iter().any(|problem| matches!(
            problem,
            SettingsProblem::Duplicate {
                what: "field id",
                ..
            }
        )),
        "the repeated field id"
    );
    assert!(
        problems
            .iter()
            .any(|problem| matches!(problem, SettingsProblem::TooDeep { .. })),
        "the field too deep"
    );
}

// covers: REQ-THROW-002
#[test]
fn layouts_of_any_shape_and_size_are_checked_without_panicking() {
    let mut deep = FieldDraft::plain("leaf");
    for level in 0..2_000 {
        deep = FieldDraft {
            id: format!("group{level}"),
            fields: vec![deep],
            ..FieldDraft::default()
        };
    }
    let mut deep_draft = draft();
    deep_draft.layout.fields.push(deep);
    let problems = Settings::check(&deep_draft).unwrap_err();
    assert!(
        problems
            .iter()
            .any(|problem| matches!(problem, SettingsProblem::TooDeep { .. }))
    );
    let mut wide = draft();
    wide.layout.fields = (0..20_000)
        .map(|index| FieldDraft::plain(&format!("f{index}")))
        .collect();
    let problems = Settings::check(&wide).unwrap_err();
    assert!(problems.contains(&SettingsProblem::TooMany {
        what: "fields",
        max: 512
    }));
    let mut repeated = draft();
    repeated.layout.fields = vec![FieldDraft::plain("same"); 300];
    let problems = Settings::check(&repeated).unwrap_err();
    let duplicates = problems
        .iter()
        .filter(|problem| matches!(problem, SettingsProblem::Duplicate { .. }))
        .count();
    assert_eq!(duplicates, 299, "every repeat is reported");
    let empty = SettingsDraft {
        sample_rate_hz: 0,
        ..SettingsDraft::default()
    };
    let problems = Settings::check(&empty).unwrap_err();
    assert!(problems.len() >= 3, "{problems:?}");
}

/// A started dictation with one part complete and its hearing wish.
fn awaiting_a_hearing() -> (Dictation, HearWish) {
    let mut dictation = start();
    let mut steps = Vec::new();
    for frame in frames(0, 0, 16_000) {
        steps.push(dictation.step(TimeMs(100), &Command::Sound(frame)));
    }
    let cut = Command::Cut {
        part: PartNo(0),
        part_start: SampleOffset(0),
        length: Samples(16_000),
        voiced: true,
    };
    steps.push(dictation.step(TimeMs(100), &cut));
    let wish = hear_wishes(&steps).remove(0);
    (dictation, wish)
}

fn heard_text(text: String) -> WishAnswer {
    WishAnswer::Heard {
        text: Spoken::new(text),
        confidence: None,
        provisional: false,
    }
}

// covers: REQ-THROW-003
#[test]
fn hostile_answers_to_a_hearing_are_refused_by_type() {
    let cases = [
        ("x".repeat(1_000_000), AnswerFault::TooLong),
        ("the left\u{0}".to_owned(), AnswerFault::ControlCharacters),
        (
            "\u{1b}[2J\u{1b}[H".to_owned(),
            AnswerFault::ControlCharacters,
        ),
        ("a ".repeat(500), AnswerFault::TooManyWords),
        ("αριστερά δεξιά".to_owned(), AnswerFault::ForeignScript),
        ("左 右 不".to_owned(), AnswerFault::ForeignScript),
    ];
    for (text, why) in cases {
        let (mut dictation, wish) = awaiting_a_hearing();
        let step = dictation.step(
            TimeMs(200),
            &Command::Result {
                wish: wish.id,
                answer: heard_text(text),
            },
        );
        assert_eq!(step.answer, Answer::Taken, "{why:?}");
        assert_eq!(
            step.failures,
            vec![Failure::AnswerRefused {
                part: PartNo(0),
                recogniser: wish.recogniser,
                why
            }]
        );
        assert!(step.events.is_empty(), "{why:?}: no phrase from it");
        assert_eq!(dictation.fault(), None);
    }
}

// covers: REQ-THROW-003
#[test]
fn answers_of_the_wrong_kind_or_to_the_wrong_wish_are_ignored_by_type() {
    let (mut dictation, wish) = awaiting_a_hearing();
    let live = WishAnswer::Live {
        text: Spoken::new("the left".to_owned()),
    };
    let placed = WishAnswer::Placed(Proposal {
        forms: Vec::new(),
        items: vec![ProposedItem {
            keep: None,
            place: Place::NotPlaced,
            certainty: Certainty::Certain,
            spans: Vec::new(),
        }],
    });
    for answer in [live, placed] {
        let step = dictation.step(
            TimeMs(200),
            &Command::Result {
                wish: wish.id,
                answer,
            },
        );
        assert_eq!(step.answer, Answer::Ignored(Ignored::WrongKind));
        assert!(step.failures.is_empty() && step.events.is_empty());
    }
    assert_eq!(dictation.waiting(), 1, "the hearing is still awaited");
    let strangers = [
        WishId {
            epoch: Epoch(0),
            number: 0,
        },
        WishId {
            epoch: Epoch(0),
            number: 999,
        },
        WishId {
            epoch: Epoch(1),
            number: wish.id.number,
        },
        WishId {
            epoch: Epoch(u32::MAX),
            number: u64::MAX,
        },
    ];
    for stranger in strangers {
        let answer = heard_text("the left".to_owned());
        let step = dictation.step(
            TimeMs(200),
            &Command::Result {
                wish: stranger,
                answer,
            },
        );
        assert_eq!(
            step.answer,
            Answer::Ignored(Ignored::UnknownWish),
            "{stranger:?}"
        );
        assert!(step.events.is_empty());
    }
    let step = dictation.step(
        TimeMs(200),
        &Command::Result {
            wish: wish.id,
            answer: heard_text("the left side".to_owned()),
        },
    );
    assert_eq!(step.answer, Answer::Taken);
    let place = place_wishes(std::slice::from_ref(&step)).remove(0);
    let again = dictation.step(
        TimeMs(200),
        &Command::Result {
            wish: wish.id,
            answer: heard_text("the right side".to_owned()),
        },
    );
    assert!(
        matches!(again.answer, Answer::Ignored(_)),
        "{:?}",
        again.answer
    );
    let step = dictation.step(
        TimeMs(300),
        &Command::Result {
            wish: place.id,
            answer: heard_text("the left".to_owned()),
        },
    );
    assert_eq!(step.answer, Answer::Ignored(Ignored::WrongKind));
    assert_eq!(dictation.waiting(), 1, "the placement is still awaited");
}

// covers: REQ-THROW-003
#[test]
fn hostile_placements_are_refused_by_type() {
    let span = |start: u32, end: u32| Span {
        source: Source::Part(PartNo(0)),
        words: WordRange { start, end },
    };
    let item = |spans: Vec<Span>| ProposedItem {
        keep: None,
        place: Place::Field {
            field: FieldId("notes".to_owned()),
            row: 0,
        },
        certainty: Certainty::Certain,
        spans,
    };
    let cases = [
        (
            vec![item(vec![span(0, 1)]); 100_000],
            PlacementFault::TooMany,
        ),
        (
            vec![item(vec![span(0, 1); 10_000])],
            PlacementFault::TooMany,
        ),
        (
            vec![item(vec![span(u32::MAX - 1, u32::MAX)])],
            PlacementFault::SpanOutOfRange,
        ),
        (
            vec![item(vec![span(u32::MAX, 0)])],
            PlacementFault::EmptySpan,
        ),
        (
            vec![item(vec![span(0, u32::MAX)])],
            PlacementFault::SpanOutOfRange,
        ),
    ];
    for (items, why) in cases {
        let (mut dictation, wish) = awaiting_a_hearing();
        let step = dictation.step(
            TimeMs(200),
            &Command::Result {
                wish: wish.id,
                answer: heard_text("the left side".to_owned()),
            },
        );
        let place = place_wishes(std::slice::from_ref(&step)).remove(0);
        let step = dictation.step(
            TimeMs(300),
            &Command::Result {
                wish: place.id,
                answer: WishAnswer::Placed(Proposal {
                    forms: Vec::new(),
                    items,
                }),
            },
        );
        assert_eq!(step.answer, Answer::Taken);
        assert_eq!(step.failures, vec![Failure::PlacementRefused { why }]);
        assert!(dictation.board().items.is_empty());
    }
}

// covers: REQ-THROW-003
#[test]
fn hostile_live_words_are_a_typed_failure() {
    let (mut dictation, _) = start_with(|_| {});
    let mut live = None;
    for frame in frames(0, 0, 32_000) {
        let step = dictation.step(TimeMs(100), &Command::Sound(frame));
        live = live.or_else(|| {
            step.wishes.iter().find_map(|wish| {
                if let Wish::ReadLive(live) = wish {
                    Some(live.clone())
                } else {
                    None
                }
            })
        });
    }
    let live = live.unwrap();
    let step = dictation.step(
        TimeMs(200),
        &Command::Result {
            wish: live.id,
            answer: WishAnswer::Live {
                text: Spoken::new("\u{0}".repeat(100_000)),
            },
        },
    );
    assert_eq!(step.answer, Answer::Taken);
    assert_eq!(step.failures, vec![Failure::LiveFailed { part: PartNo(0) }]);
    assert!(step.live.is_empty());
}

// covers: REQ-THROW-001, REQ-THROW-004
#[test]
fn pause_and_unpause_after_the_end_are_typed_answers() {
    let (mut dictation, _) = start_with(|draft| draft.live_words = false);
    dictation.step(
        TimeMs(100),
        &Command::Stop {
            next_part: PartNo(0),
        },
    );
    assert!(dictation.is_finished());
    let step = dictation.step(TimeMs(200), &Command::Pause);
    assert_eq!(step.answer, Answer::Refused(Refused::Finished));
    assert_eq!(dictation.fault(), None);
    let (mut paused, _) = start_with(|draft| draft.live_words = false);
    paused.step(TimeMs(100), &Command::Pause);
    paused.step(
        TimeMs(100),
        &Command::Stop {
            next_part: PartNo(0),
        },
    );
    assert!(paused.is_finished());
    let step = paused.step(TimeMs(200), &Command::Unpause);
    assert_eq!(step.answer, Answer::Refused(Refused::Finished));
    assert_eq!(paused.fault(), None);
}

// covers: REQ-THROW-001
#[test]
fn rebuilding_from_broken_events_is_a_typed_fault() {
    let (mut dictation, _) = start_with(|draft| draft.live_words = false);
    let wishes = hear_wishes(&speak(&mut dictation, 100, 0, 0, 16_000));
    heard(&mut dictation, 200, wishes[0].id, "the left side");
    dictation.step(TimeMs(300), &Command::Pause);
    dictation.step(TimeMs(300), &Command::Unpause);
    let events = dictation.events().to_vec();
    assert!(
        Dictation::rebuild(Vec::new(), TimeMs(0)).is_err(),
        "no events"
    );
    assert!(
        Dictation::rebuild(events[1..].to_vec(), TimeMs(0)).is_err(),
        "no start"
    );
    let mut doubled = events.clone();
    doubled.push(events[events.len() - 1].clone());
    assert!(
        Dictation::rebuild(doubled, TimeMs(0)).is_err(),
        "an event twice"
    );
    let mut swapped = events.clone();
    let last = swapped.len() - 1;
    swapped.swap(1, last);
    assert!(
        Dictation::rebuild(swapped, TimeMs(0)).is_err(),
        "events out of order"
    );
    let mut rng = Rng::new(7);
    for _ in 0..200 {
        let mut shuffled = events.clone();
        for index in (1..shuffled.len()).rev() {
            let other = rng.below(index as u64 + 1) as usize;
            shuffled.swap(index, other);
        }
        if rng.chance(500) {
            shuffled.truncate(rng.below(shuffled.len() as u64 + 1) as usize);
        }
        if let Ok((rebuilt, step)) = Dictation::rebuild(shuffled, TimeMs(rng.next())) {
            assert!(
                !matches!(step.answer, Answer::Fault(_)),
                "a rebuild that is taken works"
            );
            assert_eq!(rebuilt.fault(), None);
        }
    }
    let (rebuilt, step) = Dictation::rebuild(events, TimeMs(0)).unwrap();
    assert!(!matches!(step.answer, Answer::Fault(_)));
    assert_eq!(rebuilt.fault(), None);
}

// Deliberate break: in crates/shruti-core/src/base/units.rs, `SampleOffset::plus`, add without a
// check (`match self.0.checked_add(count.0) {` becomes `match Some(self.0 + count.0) {`). A
// part that starts near the end of the sound clock then overflows when it is committed, and the
// step panics: `a_part_at_the_end_of_the_sound_clock_is_heard_without_a_fault` and the fuzzer
// `random_commands_answers_and_moments_never_make_a_step_fault` fail.
