//! The streamed live pass: when the live recogniser is a streamer, each open part's sound goes
//! to a `LiveFeed` as it arrives and the client gets live words before the part is cut; the
//! record path never waits on it, the kill switch and the budget stop it, and the config file
//! takes a streamer only for live words.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::wildcard_enum_match_arm,
    clippy::arithmetic_side_effects,
    clippy::cognitive_complexity,
    missing_docs,
    unused_results
)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use shruti_core::{
    DurationMs, EventKind, FieldDraft, Frame, LanguageDraft, LayoutDraft, PartNo, RecogniserDraft,
    SampleOffset, SampleRate, Samples, Script, SettingsDraft, TimeMs,
};
use shruti_hear::fakes::{Scripted, ScriptedRecogniser};
use shruti_hear::{FakeClock, HearFailure, Recognise, World};
use shruti_serve::Metrics;
use shruti_serve::live_feed::LiveStreamer;
use shruti_server::contract::fixture::AccessList;
use shruti_server::{
    Caller, ClientCommand, ClientMessage, CountingIds, Hub, HubParts, HubSettings, Profile, Role,
    ServerMessage, Session, Worlds,
};
use shruti_setu::{LiveStream, LiveWords, SpendLimits, Streamer};

const PROFILE: &str = "notes";
const HEARD: &str = "valve two is closed";
/// A frame of a quarter second at 16 kHz.
const FRAME: u64 = 4_000;
/// Frames in a part: two seconds, past the first reading of live words (1.2 s).
const FRAMES: u64 = 8;

/// What the fake service was sent.
#[derive(Default)]
struct Seen {
    opened: AtomicU64,
    samples: AtomicU64,
}

/// A fake streaming service: it hears "hello" for good and " there" so far once it has sound,
/// or, stalled, never answers and takes ten seconds to finish.
#[derive(Clone)]
struct FakeStreamer {
    seen: Arc<Seen>,
    stalled: bool,
}

impl Streamer for FakeStreamer {
    fn open(
        &mut self,
        _language: &str,
        _sample_rate: SampleRate,
        _words: &[String],
    ) -> Result<Box<dyn LiveStream>, HearFailure> {
        self.seen.opened.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeStream {
            seen: Arc::clone(&self.seen),
            stalled: self.stalled,
            pushed: 0,
            said: false,
        }))
    }

    fn name(&self) -> &str {
        "fake-stream"
    }
}

struct FakeStream {
    seen: Arc<Seen>,
    stalled: bool,
    pushed: u64,
    said: bool,
}

impl LiveStream for FakeStream {
    fn push(&mut self, sound: &[i16]) -> Result<(), HearFailure> {
        let samples = u64::try_from(sound.len()).unwrap();
        self.pushed += samples;
        self.seen.samples.fetch_add(samples, Ordering::SeqCst);
        Ok(())
    }

    fn poll(&mut self) -> Vec<LiveWords> {
        if self.stalled || self.said || self.pushed == 0 {
            return Vec::new();
        }
        self.said = true;
        vec![LiveWords::settled("hello"), LiveWords::moving(" there")]
    }

    fn failure(&mut self) -> Option<HearFailure> {
        None
    }

    fn dropped(&self) -> u64 {
        0
    }

    fn finish(self: Box<Self>, _budget: DurationMs) -> Result<Vec<LiveWords>, HearFailure> {
        std::thread::sleep(Duration::from_secs(10));
        Ok(Vec::new())
    }
}

/// A scripted record path and the streamer's live pass, as the binary's worlds make them.
struct StreamWorlds {
    streamer: Mutex<LiveStreamer>,
    metrics: Arc<Metrics>,
}

impl Worlds for StreamWorlds {
    fn make(&self, _settings: &shruti_core::Settings) -> World {
        let mut recognisers: BTreeMap<String, Box<dyn Recognise + Send>> = BTreeMap::new();
        let recogniser = ScriptedRecogniser::new(vec![Scripted::text(HEARD)]);
        recognisers.insert("local".to_owned(), Box::new(recogniser));
        let mut world = World::new(recognisers, Box::new(FakeClock::default()));
        let streamer = self.streamer.lock().unwrap();
        world.listen = Some(Box::new(streamer.listen(Arc::clone(&self.metrics), None)));
        world
    }
}

struct Run {
    hub: Hub,
    seen: Arc<Seen>,
    metrics: Arc<Metrics>,
}

fn run(stalled: bool, limits: SpendLimits) -> Run {
    let seen = Arc::new(Seen::default());
    let fake = FakeStreamer {
        seen: Arc::clone(&seen),
        stalled,
    };
    let metrics = Arc::new(Metrics::new());
    let worlds = StreamWorlds {
        streamer: Mutex::new(LiveStreamer::new(Box::new(fake), limits)),
        metrics: Arc::clone(&metrics),
    };
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![LanguageDraft::new("en", &[Script::Latin])],
        recognisers: vec![RecogniserDraft::new("local")],
        layout: LayoutDraft {
            fields: vec![FieldDraft::plain("notes")],
        },
        live_words: true,
        placement: false,
        ..SettingsDraft::default()
    };
    let mut profiles = BTreeMap::new();
    profiles.insert(PROFILE.to_owned(), Profile::from_draft(&draft).unwrap());
    let settings = HubSettings {
        profiles,
        ..HubSettings::default()
    };
    let access = AccessList::default();
    access.allow("speaker", Role::Speaker);
    let mut parts = HubParts::new(settings, Box::new(worlds), Box::new(CountingIds::new("d")));
    parts.clock = Arc::new(FakeClock::at(TimeMs(1_000)));
    parts.authorise = Arc::new(access);
    let hub = Hub::start(parts).unwrap().0;
    Run { hub, seen, metrics }
}

fn speaker(hub: &Hub) -> Session {
    let session = hub
        .open(&Caller::new("speaker"), PROFILE, Role::Speaker)
        .unwrap();
    let _welcome = session.pull_all();
    session
}

/// Sends frame `number` of part 0.
fn frame(session: &Session, number: u64) {
    let command = ClientCommand::Sound(Frame {
        part: PartNo(0),
        part_start: SampleOffset(0),
        offset: Samples(number * FRAME),
        pcm: vec![900; 4_000],
    });
    session
        .send(ClientMessage {
            ask: number + 1,
            command,
        })
        .unwrap();
}

/// Cuts part 0 after all its frames.
fn cut(session: &Session) {
    let command = ClientCommand::Cut {
        part: PartNo(0),
        part_start: SampleOffset(0),
        length: Samples(FRAMES * FRAME),
        voiced: true,
    };
    session.send(ClientMessage { ask: 100, command }).unwrap();
}

/// The live words among the messages, as `settled|moving`.
fn live_words(messages: &[ServerMessage]) -> Vec<String> {
    messages
        .iter()
        .filter_map(|message| match message {
            ServerMessage::Live(live) => Some(format!(
                "{}|{}",
                live.settled.as_str(),
                live.moving.as_str()
            )),
            _ => None,
        })
        .collect()
}

/// Whether the messages hold the part's phrase.
fn has_phrase(messages: &[ServerMessage]) -> bool {
    messages.iter().any(|message| {
        matches!(message, ServerMessage::Event(event) if matches!(event.kind, EventKind::Phrase(_)))
    })
}

/// Sends every frame of part 0; the messages they brought.
fn speak(session: &Session) -> Vec<ServerMessage> {
    let mut messages = Vec::new();
    for number in 0..FRAMES {
        frame(session, number);
        messages.extend(session.pull_all());
    }
    messages
}

// covers: REQ-SERVE-045
#[test]
fn live_words_from_a_streamer_reach_the_client_while_the_part_is_open() {
    let run = run(false, SpendLimits::default());
    let session = speaker(&run.hub);
    let before_cut = speak(&session);
    let live = live_words(&before_cut);
    assert!(!live.is_empty(), "live words before the cut");
    assert!(live.iter().any(|words| words.contains("hello")), "{live:?}");
    assert_eq!(
        run.seen.samples.load(Ordering::SeqCst),
        FRAMES * FRAME,
        "every frame streamed as it came"
    );
    cut(&session);
    let after = session.pull_all();
    assert!(has_phrase(&after), "the record path heard the part");
    assert_eq!(
        run.seen.opened.load(Ordering::SeqCst),
        1,
        "one stream a part"
    );
    let numbers = run.metrics.snapshot(None);
    assert_eq!(numbers.get("shruti_live_streams_opened_total"), 1);
    assert_eq!(numbers.get("shruti_live_stream_failures_total"), 0);
    assert_eq!(numbers.get("shruti_live_dropped_ms_total"), 0);
}

// covers: REQ-SERVE-046
#[test]
fn a_stalled_streamer_never_delays_the_parts_phrase() {
    let run = run(true, SpendLimits::default());
    let session = speaker(&run.hub);
    let before_cut = speak(&session);
    assert!(!has_phrase(&before_cut), "no phrase before the cut");
    let began = Instant::now();
    cut(&session);
    let after = session.pull_all();
    assert!(has_phrase(&after), "the phrase comes at the cut");
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "the cut did not wait for the stream: {:?}",
        began.elapsed()
    );
}

// covers: REQ-SERVE-047
#[test]
fn the_kill_switch_stops_a_streamers_pushes_and_live_words_at_once() {
    let run = run(false, SpendLimits::default());
    let session = speaker(&run.hub);
    frame(&session, 0);
    let sent = run.seen.samples.load(Ordering::SeqCst);
    assert_eq!(sent, FRAME);
    run.metrics.stop_live(true);
    let mut messages = Vec::new();
    for number in 1..FRAMES {
        frame(&session, number);
        messages.extend(session.pull_all());
    }
    assert_eq!(
        run.seen.samples.load(Ordering::SeqCst),
        sent,
        "nothing sent while stopped"
    );
    assert!(
        live_words(&messages).is_empty(),
        "no live words while stopped"
    );
    cut(&session);
    assert!(has_phrase(&session.pull_all()), "the record path goes on");
}

// covers: REQ-SERVE-049
#[test]
fn a_spent_live_budget_stops_the_live_words_and_the_phrases_still_come() {
    let limits = SpendLimits::default().provider("fake-stream", 0);
    let run = run(false, limits);
    let session = speaker(&run.hub);
    let before_cut = speak(&session);
    assert!(live_words(&before_cut).is_empty(), "no live words");
    assert_eq!(
        run.seen.samples.load(Ordering::SeqCst),
        0,
        "nothing streamed"
    );
    cut(&session);
    assert!(has_phrase(&session.pull_all()), "the record path goes on");
}

const FILE: &str = r#"
[server]
listen = [{ address = "127.0.0.1:7700" }]

[authorise]
mode = "tokens"
[[authorise.tokens]]
principal = "desk"
token_env = "DESK_TOKEN"
roles = ["speaker"]

[recognisers.stand-in]
kind = "scripted"
text = "valve two is closed"

[recognisers.live]
kind = "soniox"
key_env = "STREAM_KEY"
keyterms_max = 20
daily_seconds = 3600
live = true

[profiles.notes.settings]
language = "en"
languages = [{ code = "en", scripts = ["latin"] }]
recognisers = [{ name = "stand-in" }]
layout = { fields = [{ id = "notes" }] }
liveWords = true
"#;

fn keys(name: &str) -> Option<String> {
    match name {
        "DESK_TOKEN" => Some("secret-of-the-desk".to_owned()),
        "STREAM_KEY" => Some("key-of-the-stream-0123".to_owned()),
        _ => None,
    }
}

// covers: REQ-SERVE-048
#[test]
fn a_streamer_is_a_recogniser_of_the_file_for_live_words_only() {
    let plan = shruti_serve::config::check(FILE, &keys).unwrap();
    let worlds = plan.start_recognisers(Arc::new(Metrics::new()));
    let settings = plan.hub.profiles[PROFILE].settings().clone();
    let world = Worlds::make(&worlds, &settings);
    assert!(world.listen.is_some(), "the streamer feeds the live pass");
    assert!(world.live.is_none(), "no batch live recogniser beside it");

    let scribe = FILE.replace("kind = \"soniox\"", "kind = \"scribe-realtime\"");
    assert!(shruti_serve::config::check(&scribe, &keys).is_ok());

    let not_live = FILE.replace("live = true\n", "");
    let all = shruti_serve::config::check(&not_live, &keys)
        .err()
        .unwrap()
        .join("\n");
    assert!(all.contains("recognisers.live: live"), "{all}");

    let named = FILE.replace("[{ name = \"stand-in\" }]", "[{ name = \"live\" }]");
    let all = shruti_serve::config::check(&named, &keys)
        .err()
        .unwrap()
        .join("\n");
    assert!(all.contains("live is a streamer"), "{all}");

    let no_key = shruti_serve::config::check(FILE, &|name: &str| {
        (name == "DESK_TOKEN").then(|| "secret-of-the-desk".to_owned())
    });
    let all = no_key.err().unwrap().join("\n");
    assert!(all.contains("STREAM_KEY is not set"), "{all}");
    assert!(!all.contains("key-of-the-stream"), "{all}");
}
