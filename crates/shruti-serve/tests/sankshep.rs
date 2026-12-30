//! Sankshep through the server as the binary runs it: off by default (no offer in the welcome, a
//! Sankshep sound does not fit); on, the welcome offers it, a part sent as packets is decoded and
//! heard like any other with the digest of its decoded samples, and a part the decoder cannot
//! decode is refused so the client sends it again as PCM. The decoder is the fake codec, in
//! process.

#![allow(
    unused_results,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cognitive_complexity
)]

mod harness;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use harness::net::{Http, Target, Version, text};
use serde_json::{Value, json};
use shruti_sankshep_sidecar::fake::{decode_all, encode, trimmed};
use shruti_sankshep_sidecar::{Decode, DecodeError, Part};
use shruti_serve::sankshep::Sankshep;

const DESK: &str = "token-of-the-test-desk";

const FILE: &str = r#"
[server]
listen = [{ address = "127.0.0.1:0" }]
shutdown_seconds = 1

[authorise]
mode = "tokens"
[[authorise.tokens]]
principal = "desk"
token_env = "DESK_TOKEN"
roles = ["speaker"]

[recognisers.stand-in]
kind = "scripted"
text = "valve two is closed"

[profiles.notes.settings]
language = "en"
languages = [{ code = "en", scripts = ["latin"] }]
recognisers = [{ name = "stand-in" }]
layout = { fields = [{ id = "notes" }] }
keepsSound = true
liveWords = false
placement = false
"#;

fn keys(name: &str) -> Option<String> {
    (name == "DESK_TOKEN").then(|| DESK.to_owned())
}

/// The fake codec's decoder, in process.
struct FakeDecode;

impl Decode for FakeDecode {
    fn decode(&self, part: Part<'_>) -> Result<Vec<i16>, DecodeError> {
        let all = decode_all(part.packets).ok_or(DecodeError::Refused)?;
        trimmed(&all, part.pre_skip, part.samples).ok_or(DecodeError::Refused)
    }
}

/// An HTTP session on the main listener.
struct Speaker {
    http: Http,
    session: String,
    welcome: Value,
    ask: u64,
}

impl Speaker {
    async fn open(address: SocketAddr) -> Speaker {
        let target = Target {
            address,
            version: Version::One,
            tls: false,
        };
        let mut http = Http::new(target).await;
        let hello = br#"{"kind":"open","profile":"notes","role":"speaker"}"#.to_vec();
        let opened = http.send("POST", "/v1/sessions", DESK, hello, None).await;
        assert_eq!(opened.status(), 201);
        let value: Value = serde_json::from_str(&text(opened).await).unwrap();
        Speaker {
            http,
            session: value["session"].as_str().unwrap().to_owned(),
            welcome: value["welcome"].clone(),
            ask: 0,
        }
    }

    async fn command(&mut self, command: Value) -> (u16, Value) {
        self.ask += 1;
        let path = format!("/v1/sessions/{}/commands", self.session);
        let body = json!({ "kind": "command", "ask": self.ask, "command": command });
        let answered = self
            .http
            .send("POST", &path, DESK, body.to_string().into_bytes(), None)
            .await;
        let status = answered.status().as_u16();
        (status, serde_json::from_str(&text(answered).await).unwrap())
    }

    /// The phrase event of a part, once it comes.
    async fn phrase(&mut self, part: u64) -> Value {
        let (mut after, began) = (0, Instant::now());
        while began.elapsed() < Duration::from_secs(20) {
            let path = format!("/v1/sessions/{}/events?after={after}&wait=1", self.session);
            let polled = self.http.send("GET", &path, DESK, Vec::new(), None).await;
            let value: Value = serde_json::from_str(&text(polled).await).unwrap();
            for message in value["messages"].as_array().unwrap() {
                if let Some(seq) = message["event"]["seq"].as_u64() {
                    after = seq;
                }
                let event = &message["event"];
                if event["kind"] == "phrase" && event["phrase"]["part"] == part {
                    return event.clone();
                }
            }
        }
        panic!("no phrase for part {part}");
    }
}

/// A Sankshep sound of a whole part.
fn sankshep_sound(part: u64, part_start: u64, packets: &[Vec<u8>], samples: usize) -> Value {
    let packets: Vec<String> = packets
        .iter()
        .map(|packet| STANDARD.encode(packet))
        .collect();
    json!({ "kind": "sound", "part": part, "partStart": part_start, "offset": 0,
        "codec": "opus", "samples": samples, "preSkip": 0, "packets": packets })
}

/// A second of a rising tone.
fn tone() -> Vec<i16> {
    (0..16_000_i32)
        .map(|n| i16::try_from((n % 200 - 100) * 40).unwrap())
        .collect()
}

// covers: REQ-SANKSHEP-003
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_sankshep_the_welcome_offers_nothing_and_a_sankshep_sound_does_not_fit() {
    let plan = shruti_serve::config::check(FILE, &keys).unwrap();
    assert!(plan.sankshep.is_none(), "off by default");
    let started = shruti_serve::app::start(plan).await.unwrap();
    let mut speaker = Speaker::open(started.addresses[0]).await;
    assert!(speaker.welcome.get("sankshep").is_none());
    let packets = encode(&tone());
    let (status, answer) = speaker
        .command(sankshep_sound(0, 0, &packets, 16_000))
        .await;
    assert_eq!(status, 400, "{answer}");
    assert_eq!(answer["path"], "message.command.codec");
}

// covers: REQ-SANKSHEP-003, REQ-SANKSHEP-004
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_sankshep_a_part_of_packets_is_decoded_and_heard_and_an_undecodable_one_refused() {
    let plan = shruti_serve::config::check(FILE, &keys).unwrap();
    let started = shruti_serve::app::start(plan).await.unwrap();
    let sankshep = Sankshep::new(Arc::new(FakeDecode), 1 << 20);
    assert!(started.served().sankshep.set(Arc::new(sankshep)).is_ok());
    let mut speaker = Speaker::open(started.addresses[0]).await;
    assert_eq!(speaker.welcome["sankshep"], true);

    let sound = tone();
    let packets = encode(&sound);
    let (status, answer) = speaker
        .command(sankshep_sound(0, 0, &packets, sound.len()))
        .await;
    assert_eq!((status, &answer["answer"]["kind"]), (200, &json!("taken")));
    let (_status, again) = speaker
        .command(sankshep_sound(0, 0, &packets, sound.len()))
        .await;
    assert_eq!(again["answer"]["kind"], "alreadyHad");
    let cut = json!({ "kind": "cut", "part": 0, "partStart": 0, "length": 16_000 });
    let (status, _answer) = speaker.command(cut).await;
    assert_eq!(status, 200);
    let phrase = speaker.phrase(0).await;
    assert_eq!(
        phrase["phrase"]["soundSha256"],
        shruti_serve::marks::sound_sha256(&sound)
    );

    let foreign = vec![vec![0x78_u8, 1, 2, 3]];
    let (status, refused) = speaker
        .command(sankshep_sound(1, 16_000, &foreign, 320))
        .await;
    assert_eq!(status, 200);
    assert_eq!(refused["answer"]["kind"], "refused");
    assert_eq!(refused["answer"]["why"]["rule"], "sankshep not decoded");
    let short = speaker
        .command(sankshep_sound(1, 16_000, &packets, 16_001))
        .await;
    assert_eq!(short.1["answer"]["why"]["rule"], "sankshep not decoded");
}
