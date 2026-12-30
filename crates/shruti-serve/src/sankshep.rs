//! Sankshep, the optional compressed sound path (`docs/sankshep.md`): off unless the config's
//! `[sankshep] enabled = true`, and gated. When on, every welcome says `sankshep: true`, and a
//! speaker may send a whole part as Opus packets. The hub decodes them in the supervised sidecar
//! (no C in the hub), hands the engine the decoded samples as an ordinary `sound`, and keeps the
//! packets beside the part: forwarded sound is their Ogg file with `compressedSha256`, and a
//! recogniser that accepts `ogg-opus` may be given that file instead of the samples.

use std::sync::Arc;

use axum::http::StatusCode;
use axum::response::Response;
use serde_json::Value;
use shruti_core::{Answer, Frame, Refused, Samples};
use shruti_json::reader::JsonProblem;
use shruti_sankshep_sidecar::ogg::compressed_sha256;
use shruti_sankshep_sidecar::{Decode, Decoder, Part};
use shruti_server::{ClientCommand, ClientMessage, Role, ServerMessage};

use crate::duplex::Read;
use crate::json::server_json;
use crate::link::Link;
use crate::served::Served;

mod read;
mod store;

pub use read::{CODEC, SankshepSound, read};
pub use store::{Kept, Store};

/// The rule of the refusal a part the decoder could not decode gets; the client sends that part
/// again as PCM.
pub const NOT_DECODED: &str = "sankshep not decoded";

/// The hub's Sankshep: its decoder and the packets it keeps.
pub struct Sankshep {
    decoder: Arc<dyn Decode>,
    store: Store,
}

impl Sankshep {
    /// Sankshep with this decoder, keeping at most `store_bytes_max` bytes of packets.
    #[must_use]
    pub fn new(decoder: Arc<dyn Decode>, store_bytes_max: u64) -> Sankshep {
        Sankshep {
            decoder,
            store: Store::new(store_bytes_max),
        }
    }

    /// Sankshep as the config says, its sidecar started at the first part.
    #[must_use]
    pub fn from_plan(plan: &crate::config::SankshepPlan) -> Sankshep {
        let decoder: Arc<dyn Decode> = Arc::new(Decoder::new(plan.decoder.clone()));
        Sankshep::new(decoder, plan.store_bytes_max)
    }

    /// The packets kept.
    #[must_use]
    pub fn store(&self) -> &Store {
        &self.store
    }
}

/// Adds `sankshep: true` to a welcome when the hub takes Sankshep parts.
pub fn announce(served: &Served, value: &mut Value) {
    if served.sankshep.get().is_some() {
        offer(value);
    }
}

/// Adds `sankshep: true` to a message when it is a welcome.
pub fn offer(value: &mut Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    if object.get("kind").and_then(Value::as_str) == Some("welcome") {
        let _old = object.insert("sankshep".to_owned(), Value::Bool(true));
    }
}

/// One message of a socket on its way to its session: ready, or a Sankshep sound to decode
/// first.
pub enum Step {
    /// Ready for the session.
    Ready(Read),
    /// A Sankshep sound, or where it does not fit.
    Sankshep(Result<SankshepSound, JsonProblem>),
}

impl Step {
    /// What the session gets: a Sankshep sound is decoded (or refused) here.
    pub async fn resolve(self, served: &Served, link: &Link) -> Read {
        match self {
            Step::Ready(read) => read,
            Step::Sankshep(Ok(sound)) => take(served, link, sound).await,
            Step::Sankshep(Err(problem)) => {
                Read::Problem(crate::json::problem_json(&problem).to_string())
            }
        }
    }
}

/// What a transport does with a Sankshep sound: the decoded samples go to the engine as a
/// `sound`; a part the decoder could not decode is refused (`NOT_DECODED`); a sender that is not
/// the speaker is not allowed; a hub without Sankshep says it does not fit.
pub async fn take(served: &Served, link: &Link, sound: SankshepSound) -> Read {
    let Some(sankshep) = served.sankshep.get() else {
        let problem = JsonProblem::new(
            "message.command.codec",
            "Sankshep is not enabled on this hub",
        );
        return Read::Problem(crate::json::problem_json(&problem).to_string());
    };
    let ask = sound.ask;
    let Some(session) = link
        .session()
        .filter(|session| session.role() == Role::Speaker)
    else {
        return Read::Reply(ServerMessage::NotAllowed { ask });
    };
    let dictation = session.dictation().as_str().to_owned();
    match decode(Arc::clone(&sankshep.decoder), &sound).await {
        Some(pcm) => {
            keep(sankshep, &dictation, &sound, &pcm);
            Read::Command(ClientMessage {
                ask,
                command: ClientCommand::Sound(Frame {
                    part: sound.part,
                    part_start: sound.part_start,
                    offset: Samples(0),
                    pcm,
                }),
            })
        }
        None => Read::Reply(ServerMessage::Answer {
            ask,
            answer: Answer::Refused(Refused::Conflict { rule: NOT_DECODED }),
        }),
    }
}

/// The part's samples, decoded on the blocking pool; `None` when the decoder could not.
async fn decode(decoder: Arc<dyn Decode>, sound: &SankshepSound) -> Option<Vec<i16>> {
    let packets = sound.packets.clone();
    let (pre_skip, samples) = (sound.pre_skip, sound.samples);
    let decoding = tokio::task::spawn_blocking(move || {
        decoder.decode(Part {
            pre_skip,
            samples,
            packets: &packets,
        })
    });
    decoding.await.ok()?.ok()
}

/// Keeps a decoded part's packets and digests beside the dictation.
fn keep(sankshep: &Sankshep, dictation: &str, sound: &SankshepSound, pcm: &[i16]) {
    let kept = Kept {
        compressed_sha256: compressed_sha256(&sound.packets),
        sound_sha256: crate::marks::sound_sha256(pcm),
        packets: sound.packets.clone().into(),
        pre_skip: sound.pre_skip,
        samples: sound.samples,
    };
    sankshep.store.keep(dictation, sound.part.0, kept);
}

/// A Sankshep sound: decoded, then sent as a command; or refused, not allowed, or not fitting.
pub(crate) async fn over_http(
    served: &Served,
    id: &str,
    session: &crate::sessions::HttpSession,
    sound: Result<SankshepSound, JsonProblem>,
) -> Response {
    let step = Step::Sankshep(sound);
    let held = session.link.lock().await;
    let Some(link) = held.as_ref() else {
        return crate::http::gone();
    };
    let read = step.resolve(served, link).await;
    drop(held);
    match read {
        Read::Command(message) => crate::http::send(served, id, session, message).await,
        Read::Reply(message) => crate::http::reply(StatusCode::OK, &server_json(&message)),
        Read::Problem(text) => crate::http::reply(
            StatusCode::BAD_REQUEST,
            &serde_json::from_str(&text).unwrap_or(Value::Null),
        ),
        Read::Sync(_) | Read::Leave | Read::Nothing => crate::http::gone(),
    }
}
