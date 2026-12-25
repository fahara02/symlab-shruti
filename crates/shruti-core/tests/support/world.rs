//! The simulated world. From one seed it makes a dictation's settings, its parts and words, the
//! faults of the network, recognisers and placer, a person who edits, undoes and answers, and
//! crashes. Everything happens on one ordered queue of moments, so a seed is a run.

use std::collections::{BTreeMap, BTreeSet};

use shruti_core::*;

use super::checks::Observer;
use super::rng::Rng;
use super::setup::{FRAME, draft, frames, place_everything, place_everything_with_questions};
use super::swarm::{Swarm, weighted};

/// What a recogniser does with one part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Behaviour {
    Correct,
    Variant,
    Fail,
    Hang,
    Foreign,
    Flood,
    Double,
    Late,
    OtherScript,
}

/// Something that happens at a moment.
#[derive(Clone, Debug)]
enum Delivery {
    Command(Command),
    Person(u8),
    Crash,
}

/// The result of one run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub digest: u64,
    pub steps: u64,
    pub phrases: u32,
    pub parts: u32,
    pub seen: BTreeSet<&'static str>,
}

/// One part as spoken.
#[derive(Clone, Debug)]
struct SpokenPart {
    start: u64,
    length: usize,
    words: Vec<&'static str>,
    language: &'static str,
}

const ENGLISH: [&str; 12] = [
    "the", "left", "right", "no", "water", "small", "12", "listed", "dust", "normal", "not", "seen",
];
const BANGLA: [&str; 4] = ["বাম", "ডান", "না", "আছে"];

/// Parts that are spoken commands when the settings have them, and words otherwise; the last
/// two are headings misheard when fields have spoken names, and questions then.
const COMMANDS: [&[&str]; 13] = [
    &["no", "left"],
    &["no", "right"],
    &["change", "water", "to", "dust"],
    &["next", "row"],
    &["go", "to", "amount"],
    &["scratch", "that"],
    &["sommery."],
    &["note"],
    &["new", "line"],
    &["full", "stop."],
    &["new", "paragraph"],
    &["next", "field"],
    &["previous", "field"],
];

/// The simulated world of one run.
pub struct World {
    rng: Rng,
    dictation: Dictation,
    observer: Observer,
    queue: BTreeMap<(u64, u64), Delivery>,
    order: u64,
    now: u64,
    parts: Vec<SpokenPart>,
    behaviours: BTreeMap<(u32, u16), Behaviour>,
    resends: BTreeMap<u32, u32>,
    deep_every: u64,
    crashes_left: u32,
    swarm: Swarm,
    /// The next deadline the last step announced; a tick before it must change nothing.
    deadline: Option<u64>,
    /// Ticks already set for announced deadlines.
    deadline_ticks: BTreeSet<u64>,
}

impl World {
    /// Builds a run from a seed.
    pub fn new(seed: u64, deep_every: u64) -> World {
        let mut rng = Rng::new(seed);
        let settings = settings_for(&mut rng);
        let (dictation, start) = Dictation::start(settings, TimeMs(0));
        let mut observer = Observer::new(format!("seed {seed}"));
        observer.see(&dictation, &start, true);
        let swarm = Swarm::draw(&mut rng);
        let crashes_left =
            u32::from(rng.chance(swarm.crash)) + u32::from(rng.chance(swarm.crash / 3));
        let mut world = World {
            rng,
            dictation,
            observer,
            queue: BTreeMap::new(),
            order: 0,
            now: 0,
            parts: Vec::new(),
            behaviours: BTreeMap::new(),
            resends: BTreeMap::new(),
            deep_every,
            crashes_left,
            swarm,
            deadline: None,
            deadline_ticks: BTreeSet::new(),
        };
        world.plan();
        world
    }

    /// Plans the parts, their frames with faults, the person, crashes and the stop.
    fn plan(&mut self) {
        let count = self.rng.between(1, 6) as u32;
        let mut start = 0;
        let mut at = 0;
        for part in 0..count {
            let length = if self.rng.chance(40) {
                0
            } else {
                self.rng.between(2, 25) as usize * FRAME / 2
            };
            let language = if self.rng.chance(100) { "bn" } else { "en" };
            let words = self.words_for(language, length);
            self.parts.push(SpokenPart {
                start,
                length,
                words,
                language,
            });
            if language == "bn" {
                self.at(
                    at,
                    Delivery::Command(Command::Language {
                        code: "bn".to_owned(),
                    }),
                );
            }
            at = self.plan_part(part, at);
            start += length as u64 + self.rng.between(0, 8000);
            at += self.rng.between(0, 1500);
        }
        for _ in 0..self.rng.between(0, 6) {
            let when = self.rng.between(0, at + 8000);
            let action = self.rng.below(7) as u8;
            self.at(when, Delivery::Person(action));
        }
        for _ in 0..self.crashes_left {
            let when = self.rng.between(0, at + 4000);
            self.at(when, Delivery::Crash);
        }
        let stop_at = at + self.rng.between(0, 3000);
        self.at(
            stop_at,
            Delivery::Command(Command::Stop {
                next_part: PartNo(count),
            }),
        );
        let mut tick = 0;
        while tick < stop_at + 120_000 {
            tick += 250;
            self.at(tick, Delivery::Command(Command::Tick));
        }
    }

    /// Words a part holds, at most what its length can carry.
    fn words_for(&mut self, language: &str, length: usize) -> Vec<&'static str> {
        let most = (length / 8000 + 2) as u64;
        let count = self.rng.between(0, most.min(6));
        if language == "en" && length > 0 && self.rng.chance(120) {
            return self.rng.pick(&COMMANDS).to_vec();
        }
        let pool: &[&'static str] = if language == "bn" { &BANGLA } else { &ENGLISH };
        (0..count).map(|_| *self.rng.pick(pool)).collect()
    }

    /// Plans the frames of one part with network faults, then its cut. Returns the time after.
    fn plan_part(&mut self, part: u32, mut at: u64) -> u64 {
        let spoken = self.parts[part as usize].clone();
        let mut sent = frames(part, spoken.start, spoken.length);
        if self.rng.chance(self.swarm.part_lost) {
            sent.clear();
        }
        let mut index = 0;
        while index < sent.len() {
            at += 100;
            let frame = sent[index].clone();
            if self.rng.chance(self.swarm.frames_swapped) && index + 1 < sent.len() {
                self.at(
                    at,
                    Delivery::Command(Command::Sound(sent[index + 1].clone())),
                );
                self.at(at + 5, Delivery::Command(Command::Sound(frame)));
                index += 2;
                continue;
            }
            if !self.rng.chance(self.swarm.frame_lost) {
                let delay = if self.rng.chance(self.swarm.frame_late) {
                    self.rng.between(0, 3000)
                } else {
                    0
                };
                self.at(at + delay, Delivery::Command(Command::Sound(frame.clone())));
            }
            if self.rng.chance(self.swarm.frame_doubled) {
                let later = at + self.rng.between(0, 2000);
                self.at(later, Delivery::Command(Command::Sound(frame)));
            }
            index += 1;
        }
        let cut = Command::Cut {
            part: PartNo(part),
            part_start: SampleOffset(spoken.start),
            length: Samples(spoken.length as u64),
            voiced: true,
        };
        if self.rng.chance(self.swarm.part_discarded) && !sent.is_empty() {
            self.at(
                at,
                Delivery::Command(Command::Discard { part: PartNo(part) }),
            );
        }
        if !sent.is_empty() || self.rng.chance(500) {
            self.at(at + 20, Delivery::Command(cut.clone()));
            if self.rng.chance(self.swarm.cut_doubled) {
                self.at(at + 400, Delivery::Command(cut));
            }
        }
        at
    }

    fn at(&mut self, when: u64, delivery: Delivery) {
        self.order += 1;
        self.queue.insert((when, self.order), delivery);
    }

    /// Runs until the queue is empty; checks that the dictation finished and every part ended.
    pub fn run(self) -> Outcome {
        self.run_keeping().0
    }

    /// Runs as `run` does, and gives back the finished dictation too.
    pub fn run_keeping(mut self) -> (Outcome, Dictation) {
        let mut guard = 0;
        while let Some(((when, _), delivery)) = self.queue.pop_first() {
            guard += 1;
            assert!(
                guard < 200_000,
                "{}: the run does not end",
                self.observer.label
            );
            self.now = when;
            if self.dictation.is_finished()
                && !matches!(delivery, Delivery::Command(Command::Result { .. }))
            {
                continue;
            }
            match delivery {
                Delivery::Command(command) => self.deliver(&command),
                Delivery::Person(action) => self.person(action),
                Delivery::Crash => self.crash(),
            }
        }
        let label = self.observer.label.clone();
        assert!(
            self.dictation.is_finished(),
            "{label}: the dictation never finished: next part {:?}, stopping {:?}, waiting {}",
            self.dictation.next_commit(),
            self.dictation.durable().stopping,
            self.dictation.waiting()
        );
        self.observer.check_all_ended(self.parts.len() as u32);
        let phrases = self
            .observer
            .endings
            .iter()
            .filter(|(_, kind)| *kind == "phrase")
            .count() as u32;
        let outcome = Outcome {
            digest: self.dictation.encoded().digest(),
            steps: self.observer.steps,
            phrases,
            parts: self.parts.len() as u32,
            seen: self.observer.seen.clone(),
        };
        (outcome, self.dictation)
    }

    /// Delivers a command and reacts to what it caused.
    fn deliver(&mut self, command: &Command) {
        let step = self.dictation.step(TimeMs(self.now), command);
        if std::env::var("SHRUTI_TRACE").is_ok() && !matches!(command, Command::Tick) {
            let kinds: Vec<u8> = step.events.iter().map(|event| event.kind.tag()).collect();
            println!(
                "{:>6} {:?} -> {:?} events {:?} wishes {} next {}",
                self.now,
                command,
                step.answer,
                kinds,
                step.wishes.len(),
                self.dictation.next_commit().0
            );
        }
        let deep = self.deep_every > 0 && self.observer.steps % self.deep_every == 0;
        self.observer.see(&self.dictation, &step, deep);
        self.check_word_lists(&step);
        self.check_deadline(command, &step);
        if let (Command::Sound(frame), Answer::Refused(Refused::Gap { expected })) =
            (command, step.answer)
        {
            self.resend(frame.part.0, expected.0);
        }
        for wish in &step.wishes {
            self.answer_wish(wish);
        }
    }

    /// A hearing's word list holds its language's words and, from the field of the cursor, only
    /// words written in that language's scripts.
    fn check_word_lists(&mut self, step: &Step) {
        let settings = self.dictation.settings();
        for wish in &step.wishes {
            let Wish::Hear(hear) = wish else { continue };
            let language = settings.language(&hear.language).unwrap();
            let fits = |word: &String| {
                word.chars()
                    .filter_map(Script::of)
                    .all(|s| language.allows(s))
            };
            assert!(
                hear.words.iter().all(fits),
                "{}: a word list crossed into another language",
                self.observer.label
            );
            if hear
                .words
                .iter()
                .any(|word| FIELD_WORDS.contains(&word.as_str()))
            {
                self.observer.seen.insert("a hearing with a field's words");
            }
        }
    }

    /// A tick before the announced deadline changes nothing; one is set for every deadline.
    fn check_deadline(&mut self, command: &Command, step: &Step) {
        let early = self.deadline.is_none_or(|deadline| self.now < deadline);
        if matches!(command, Command::Tick) && early && !self.dictation.is_finished() {
            let quiet =
                step.events.is_empty() && step.wishes.is_empty() && step.failures.is_empty();
            assert!(
                quiet && step.notes.is_empty() && step.live.is_empty(),
                "{}: a tick at {} before the deadline {:?} changed something",
                self.observer.label,
                self.now,
                self.deadline
            );
        }
        self.deadline = step.next_deadline.map(|moment| moment.0);
        if let Some(moment) = self.deadline {
            if self.deadline_ticks.insert(moment) {
                self.at(moment, Delivery::Command(Command::Tick));
            }
        }
    }

    /// Sends a part again from `offset`, as a client that keeps its sound does; at most 6 times.
    fn resend(&mut self, part: u32, offset: u64) {
        let count = self.resends.entry(part).or_insert(0);
        *count += 1;
        if *count > 6 {
            return;
        }
        let spoken = self.parts[part as usize].clone();
        let mut at = self.now + 50;
        for frame in frames(part, spoken.start, spoken.length) {
            if frame.offset.0 + frame.pcm.len() as u64 > offset {
                at += 10;
                self.at(at, Delivery::Command(Command::Sound(frame)));
            }
        }
        let cut = Command::Cut {
            part: PartNo(part),
            part_start: SampleOffset(spoken.start),
            length: Samples(spoken.length as u64),
            voiced: true,
        };
        self.at(at + 10, Delivery::Command(cut));
    }

    /// Plans the world's answer to a wish.
    fn answer_wish(&mut self, wish: &Wish) {
        match wish {
            Wish::Hear(hear) => self.answer_hearing(hear),
            Wish::ReadLive(live) => {
                let text = self.text_of(live.part.0, Behaviour::Correct);
                let delay = self.rng.between(50, 4000);
                let answer = if self.rng.chance(self.swarm.live_fails) {
                    WishAnswer::Failed(WishFailed::Error)
                } else {
                    WishAnswer::Live { text }
                };
                self.at(
                    self.now + delay,
                    Delivery::Command(Command::Result {
                        wish: live.id,
                        answer,
                    }),
                );
            }
            Wish::Place(place) => self.answer_placement(place.id),
            Wish::Forget(_) => {}
        }
    }

    /// A recogniser answers, differs, fails, hangs, floods or answers twice.
    fn answer_hearing(&mut self, hear: &HearWish) {
        let key = (hear.part.0, hear.recogniser.0);
        let behaviour = match self.behaviours.get(&key) {
            Some(known) => *known,
            None => {
                let all = [
                    Behaviour::Correct,
                    Behaviour::Variant,
                    Behaviour::Fail,
                    Behaviour::Hang,
                    Behaviour::Foreign,
                    Behaviour::Flood,
                    Behaviour::Double,
                    Behaviour::Late,
                    Behaviour::OtherScript,
                ];
                let chosen = all[weighted(&mut self.rng, &self.swarm.behaviours)];
                self.behaviours.insert(key, chosen);
                chosen
            }
        };
        let delay = match behaviour {
            Behaviour::Late => hear.until.0.saturating_sub(self.now) + self.rng.between(1, 5000),
            _ => self.rng.between(100, 2500),
        };
        let answer = match behaviour {
            Behaviour::Hang => return,
            Behaviour::Fail => WishAnswer::Failed(WishFailed::Unavailable),
            _ => WishAnswer::Heard {
                text: self.text_of(hear.part.0, behaviour),
                confidence: Permille::new(self.rng.below(1001) as u16),
                provisional: false,
            },
        };
        self.at(
            self.now + delay,
            Delivery::Command(Command::Result {
                wish: hear.id,
                answer: answer.clone(),
            }),
        );
        if behaviour == Behaviour::Double {
            let again = self.now + delay + self.rng.between(0, 500);
            self.at(
                again,
                Delivery::Command(Command::Result {
                    wish: hear.id,
                    answer,
                }),
            );
        }
    }

    /// What a recogniser with a behaviour writes for a part.
    fn text_of(&mut self, part: u32, behaviour: Behaviour) -> Spoken {
        let words = self
            .parts
            .get(part as usize)
            .map(|p| p.words.clone())
            .unwrap_or_default();
        let text = match behaviour {
            Behaviour::Variant => words
                .iter()
                .map(|word| match *word {
                    "left" => "right",
                    "right" => "left",
                    "no" => "",
                    other => other,
                })
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
            Behaviour::Foreign => "привет мир как дела".to_owned(),
            Behaviour::OtherScript => "বাম দিকে না".to_owned(),
            Behaviour::Flood => vec!["word"; 500].join(" "),
            _ => words.join(" "),
        };
        Spoken::new(text)
    }

    /// The placer places everything, places wrongly, fails or hangs.
    fn answer_placement(&mut self, wish: WishId) {
        let choice = weighted(&mut self.rng, &self.swarm.placer);
        let delay = self.rng.between(50, 3000);
        let answer = match choice {
            0 => return,
            1 => WishAnswer::Failed(WishFailed::Error),
            2 => WishAnswer::Placed(self.wrong_placement()),
            4 => WishAnswer::Placed(place_everything_with_questions(self.dictation.board())),
            _ if self.rng.chance(300) => WishAnswer::Placed(self.structured_placement()),
            _ => WishAnswer::Placed(place_everything(self.dictation.board())),
        };
        self.at(
            self.now + delay,
            Delivery::Command(Command::Result { wish, answer }),
        );
    }

    /// A placement for a structured form: every decisive word stands alone in the field "side",
    /// which holds a decisive word by itself; the other words go to "notes".
    fn structured_placement(&mut self) -> Proposal {
        let board = self.dictation.board();
        let mut items = Vec::new();
        for item in place_everything(board).items {
            for span in &item.spans {
                if let Some(text) = board.sources.get(span.source) {
                    items.extend(structured_span(text, *span));
                }
            }
        }
        Proposal {
            forms: Vec::new(),
            items,
        }
    }

    /// A placement with one fault in it.
    fn wrong_placement(&mut self) -> Proposal {
        let mut proposal = place_everything(self.dictation.board());
        if self.rng.chance(250) {
            // Leaves the last item's words out: taken, and the miss is reported.
            proposal.items.pop();
            return proposal;
        }
        let Some(item) = proposal.items.first_mut() else {
            return proposal;
        };
        match self.rng.below(4) {
            0 => {
                item.place = Place::Field {
                    field: FieldId("nowhere".to_owned()),
                    row: 0,
                }
            }
            1 => item.spans.push(item.spans[0]),
            2 => item.spans[0].words.end += 1000,
            _ => {
                item.place = Place::Field {
                    field: FieldId("name".to_owned()),
                    row: 0,
                }
            }
        }
        proposal
    }

    /// The person acts on what is on the page now.
    fn person(&mut self, action: u8) {
        let board = self.dictation.board();
        let items: Vec<ItemId> = board.items.iter().map(|item| item.id).collect();
        let questions: Vec<QuestionId> = board.questions.keys().copied().collect();
        let command = match action {
            0 => Command::Undo { part: None },
            1 if !items.is_empty() => Command::Edited {
                items: vec![*self.rng.pick(&items)],
            },
            2 if !questions.is_empty() => {
                let question = *self.rng.pick(&questions);
                let replies = [
                    Reply::Choose(0),
                    Reply::Choose(1),
                    Reply::Dismiss,
                    Reply::Typed(Spoken::new("typed words".to_owned())),
                ];
                Command::Answer {
                    question,
                    reply: self.rng.pick(&replies).clone(),
                }
            }
            3 if self.rng.chance(500) => Command::Focus(Focus {
                field: Some(FieldId("summary".to_owned())),
                row: 0,
                only: false,
            }),
            3 => Command::Focus(Focus {
                field: Some(FieldId("name".to_owned())),
                row: 1,
                only: false,
            }),
            4 => Command::Pause,
            5 => Command::Unpause,
            _ => Command::Edited {
                items: vec![ItemId(9_999)],
            },
        };
        self.deliver(&command);
        if action == 4 {
            self.at(self.now + 300, Delivery::Command(Command::Unpause));
        }
    }

    /// The process dies: the dictation is rebuilt from its events; a client that keeps its sound
    /// sends every part not committed again.
    fn crash(&mut self) {
        if std::env::var("SHRUTI_TRACE").is_ok() {
            println!("{:>6} CRASH and rebuild", self.now);
        }
        let events = self.dictation.events().to_vec();
        let (dictation, step) = Dictation::rebuild(events, TimeMs(self.now))
            .unwrap_or_else(|fault| panic!("{}: rebuild {fault:?}", self.observer.label));
        self.dictation = dictation;
        self.observer.see(&self.dictation, &step, true);
        self.deadline = step.next_deadline.map(|moment| moment.0);
        if !self.dictation.settings().keeps_sound() || self.dictation.is_finished() {
            return;
        }
        let from = self.dictation.next_commit().0;
        let parts: BTreeSet<u32> = (from..self.parts.len() as u32).collect();
        for part in parts {
            self.resends.remove(&part);
            self.resend(part, 0);
        }
    }
}

/// Settings drawn from the seed.
fn settings_for(rng: &mut Rng) -> Settings {
    let mut draft = draft();
    draft.second_hearing = rng.chance(500);
    draft.keeps_sound = rng.chance(500);
    draft.live_words = rng.chance(500);
    draft.placement = rng.chance(850);
    draft.limits.part_wait_ms = *rng.pick(&[0, 500, 1500]);
    draft.limits.parallel_hearings_max = rng.between(1, 6);
    draft.limits.answer_chars_max = 1_000;
    if rng.chance(300) {
        let mut backup = RecogniserDraft::new("backup");
        backup.languages = vec!["en".to_owned()];
        draft.recognisers.insert(1, backup);
    }
    // Parts are at most 1.25 s long: a first reading after 400 ms leaves time for live words
    // to come back while the part is still open.
    draft.limits.live_first_ms = *rng.pick(&[400, 1_200]);
    draft.third_hearing = rng.chance(500);
    draft.switch_language_by_script = rng.chance(500);
    if rng.chance(600) {
        add_spoken_commands(&mut draft);
    }
    Settings::check(&draft).expect("simulated settings are valid")
}

/// Words the field "summary" and the group's field "name" carry for hearings; one in another
/// script, which must never go with an English hearing.
const FIELD_WORDS: [&str; 3] = ["dust", "seen", "বাম"];

/// Spoken commands, patterns, field words and spoken names of fields, in English: the names
/// make phrases close to them headings misheard.
fn add_spoken_commands(draft: &mut SettingsDraft) {
    let english = &mut draft.languages[0];
    english.commands = vec![
        ("scratch that".to_owned(), VoiceCommand::UndoLast),
        ("next row".to_owned(), VoiceCommand::NextRow),
        ("new line".to_owned(), VoiceCommand::NewLine),
        ("full stop".to_owned(), VoiceCommand::FullStop),
        ("new paragraph".to_owned(), VoiceCommand::NewParagraph),
        ("next field".to_owned(), VoiceCommand::NextField),
        ("previous field".to_owned(), VoiceCommand::PreviousField),
    ];
    let pattern = |command, prefix: &str, middle: &str| CommandPattern {
        command,
        prefix: prefix.to_owned(),
        middle: middle.to_owned(),
    };
    english.patterns = vec![
        pattern(VoiceCommand::CorrectLast, "no", ""),
        pattern(VoiceCommand::Change, "change", "to"),
        pattern(VoiceCommand::GoTo, "go to", ""),
    ];
    let fields = &mut draft.layout.fields;
    fields[1].words = FIELD_WORDS.iter().map(|word| (*word).to_owned()).collect();
    fields[2].fields[0].words = vec!["seen".to_owned()];
    fields[2].fields[1].names = vec![("en".to_owned(), "amount".to_owned())];
    fields[0].names = vec![("en".to_owned(), "notes".to_owned())];
    fields[1].names = vec![("en".to_owned(), "summary".to_owned())];
}

/// One item of a structured placement.
fn structured_item(field: &str, source: Source, start: u32, end: u32) -> ProposedItem {
    ProposedItem {
        keep: None,
        place: Place::Field {
            field: FieldId(field.to_owned()),
            row: 0,
        },
        certainty: Certainty::Certain,
        spans: vec![Span {
            source,
            words: WordRange { start, end },
        }],
    }
}

/// The items of one span on a structured form: decisive words alone in "side", the rest in
/// "notes".
fn structured_span(text: &SourceText, span: Span) -> Vec<ProposedItem> {
    let mut items = Vec::new();
    let mut run: Option<u32> = None;
    for word in span.words.start..span.words.end {
        let decisive = text.decisive.get(word as usize).copied().unwrap_or(false);
        if !decisive {
            run = run.or(Some(word));
            continue;
        }
        if let Some(start) = run.take() {
            items.push(structured_item("notes", span.source, start, word));
        }
        items.push(structured_item("side", span.source, word, word + 1));
    }
    if let Some(start) = run {
        items.push(structured_item("notes", span.source, start, span.words.end));
    }
    items
}
