//! The `speakers` message in JSON (`docs/protocol.md`):
//!
//! ```js
//! { kind: "speakers", speakers: { part: 4, speaker: 2,
//!     turns: [{ fromWord: 0, toWord: 6, speaker: 2, confidence: 912 }],
//!     people: [{ speaker: 2, role: "interviewer", enrolled: null }] } }
//! ```

use serde_json::{Value, json};
use shruti_server::Speakers;

/// `{ kind: "speakers", speakers: { part, speaker, turns, people } }`.
#[must_use]
pub fn speakers_json(speakers: &Speakers) -> Value {
    let turns: Vec<Value> = speakers
        .turns
        .iter()
        .map(|turn| {
            json!({
                "fromWord": turn.from_word,
                "toWord": turn.to_word,
                "speaker": turn.speaker,
                "confidence": turn.confidence.map(shruti_core::Permille::get),
            })
        })
        .collect();
    let people: Vec<Value> = speakers
        .people
        .iter()
        .map(|person| {
            json!({ "speaker": person.speaker, "role": person.role, "enrolled": person.enrolled })
        })
        .collect();
    json!({
        "kind": "speakers",
        "speakers": {
            "part": speakers.part.0,
            "speaker": speakers.speaker,
            "turns": turns,
            "people": people,
        },
    })
}

#[cfg(test)]
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
mod tests {
    use super::*;
    use shruti_core::{PartNo, Permille};
    use shruti_server::{Person, WordTurn};

    // covers: REQ-SPEAKERS-006
    #[test]
    fn the_message_has_the_documented_shape() {
        let speakers = Speakers::new(
            PartNo(4),
            Some(2),
            vec![WordTurn::new((0, 6), 2, Permille::new(912))],
            vec![Person::new(2, Some("interviewer".to_owned()), None)],
        );
        let wanted = json!({ "kind": "speakers", "speakers": { "part": 4, "speaker": 2,
            "turns": [{ "fromWord": 0, "toWord": 6, "speaker": 2, "confidence": 912 }],
            "people": [{ "speaker": 2, "role": "interviewer", "enrolled": null }] } });
        assert_eq!(speakers_json(&speakers), wanted);
    }
}
