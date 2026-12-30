//! Reading a Sankshep sound command: a whole part as Opus packets (`docs/protocol.md`).
//!
//! `{ kind: "command", ask, command: { kind: "sound", part, partStart, offset: 0,
//! codec: "opus", samples, preSkip, packets: ["<base64>", ...] } }`

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use shruti_core::{PartNo, SampleOffset};
use shruti_json::reader::{JsonProblem, Object};
use shruti_sankshep_sidecar::wire::{PACKET_BYTES_MAX, PACKETS_MAX, PRE_SKIP_MAX, SAMPLES_MAX};

/// The codec id a Sankshep sound names.
pub const CODEC: &str = "opus";

/// A Sankshep sound command as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SankshepSound {
    /// The command's ask.
    pub ask: u64,
    /// The part.
    pub part: PartNo,
    /// Its first sample on the dictation's clock.
    pub part_start: SampleOffset,
    /// Its samples at 16 kHz: what the packets decode to after the pre-skip.
    pub samples: u32,
    /// Samples at 16 kHz to drop from the start of the decoded sound.
    pub pre_skip: u32,
    /// The packets, in order.
    pub packets: Vec<Vec<u8>>,
}

/// A client's text as a Sankshep sound: `None` when it is not one (a sound command without a
/// `codec`, or any other message), else the sound or where it does not fit.
#[must_use]
pub fn read(text: &str) -> Option<Result<SankshepSound, JsonProblem>> {
    if !text.contains("\"codec\"") {
        return None;
    }
    let value: Value = serde_json::from_str(text).ok()?;
    let message = value.as_object()?;
    let command = message.get("command")?;
    let is_sound = message.get("kind")?.as_str()? == "command"
        && command.get("kind")?.as_str()? == "sound"
        && command.get("codec").is_some();
    is_sound.then(|| read_message(&value))
}

/// The whole message.
fn read_message(value: &Value) -> Result<SankshepSound, JsonProblem> {
    let message = Object::open(value, "message", &["kind", "ask", "command"])?;
    let ask = message.whole("ask")?;
    let known = [
        "kind",
        "part",
        "partStart",
        "offset",
        "codec",
        "samples",
        "preSkip",
        "packets",
    ];
    let command = Object::open(message.required("command")?, "message.command", &known)?;
    if command.string("codec")? != CODEC {
        return Err(JsonProblem::new(
            &command.path_of("codec"),
            "expected \"opus\"",
        ));
    }
    if command.whole::<u64>("offset")? != 0 {
        return Err(JsonProblem::new(
            &command.path_of("offset"),
            "a Sankshep sound is a whole part: 0",
        ));
    }
    Ok(SankshepSound {
        ask,
        part: PartNo(command.whole("part")?),
        part_start: SampleOffset(command.whole("partStart")?),
        samples: bounded(&command, "samples", 1, SAMPLES_MAX)?,
        pre_skip: bounded(&command, "preSkip", 0, PRE_SKIP_MAX)?,
        packets: packets(&command)?,
    })
}

/// A whole number within bounds.
fn bounded(object: &Object<'_>, key: &str, low: u32, high: u32) -> Result<u32, JsonProblem> {
    let value: u32 = object.whole(key)?;
    if value < low || value > high {
        let problem = format!("expected {low} to {high}");
        return Err(JsonProblem::new(&object.path_of(key), &problem));
    }
    Ok(value)
}

/// The packets: 1 to 1600, each 1 to 1275 bytes in base64.
fn packets(object: &Object<'_>) -> Result<Vec<Vec<u8>>, JsonProblem> {
    let items = object.array("packets")?;
    if items.is_empty() || items.len() > PACKETS_MAX {
        let problem = format!("expected 1 to {PACKETS_MAX} packets");
        return Err(JsonProblem::new(&object.path_of("packets"), &problem));
    }
    items
        .into_iter()
        .map(|(item, path)| {
            let text = item
                .as_str()
                .ok_or_else(|| JsonProblem::new(&path, "expected base64 text"))?;
            let bytes = STANDARD
                .decode(text.as_bytes())
                .map_err(|_bad| JsonProblem::new(&path, "expected base64 (standard alphabet)"))?;
            if bytes.is_empty() || bytes.len() > PACKET_BYTES_MAX {
                let problem = format!("expected 1 to {PACKET_BYTES_MAX} bytes");
                return Err(JsonProblem::new(&path, &problem));
            }
            Ok(bytes)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn message(command: &Value) -> String {
        json!({ "kind": "command", "ask": 4, "command": command }).to_string()
    }

    fn good() -> Value {
        json!({ "kind": "sound", "part": 2, "partStart": 32_000, "offset": 0, "codec": "opus",
            "samples": 640, "preSkip": 0, "packets": [STANDARD.encode([1_u8, 2, 3])] })
    }

    // covers: REQ-SANKSHEP-002
    #[test]
    fn a_sankshep_sound_is_read_and_any_other_message_is_left_alone() {
        let sound = read(&message(&good())).unwrap().unwrap();
        assert_eq!((sound.ask, sound.part, sound.samples), (4, PartNo(2), 640));
        assert_eq!(sound.packets, vec![vec![1, 2, 3]]);
        let pcm = json!({ "kind": "sound", "part": 0, "partStart": 0, "offset": 0,
            "pcm16le": "AAA=" });
        assert!(read(&message(&pcm)).is_none());
        assert!(read(r#"{"kind":"command","ask":1,"command":{"kind":"cut"}}"#).is_none());
    }

    // covers: REQ-SANKSHEP-002
    #[test]
    fn a_sankshep_sound_out_of_bounds_is_refused_by_name() {
        let cases = [
            ("codec", json!("aac"), "message.command.codec"),
            ("offset", json!(320), "message.command.offset"),
            ("samples", json!(0), "message.command.samples"),
            ("preSkip", json!(5_000), "message.command.preSkip"),
            ("packets", json!([]), "message.command.packets"),
            ("packets", json!(["%%"]), "message.command.packets[0]"),
        ];
        for (key, bad, path) in cases {
            let mut command = good();
            command[key] = bad;
            let problem = read(&message(&command)).unwrap().unwrap_err();
            assert_eq!(problem.path, path, "{key}");
        }
    }
}
