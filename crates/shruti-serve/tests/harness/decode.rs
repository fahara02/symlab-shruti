//! The hub's messages read back from the wire, JSON and protobuf, the way a client would, so the
//! contract suite can compare them. The decoders read what the suite and the end-to-end tests
//! meet; anything else fails the test loudly rather than being guessed. A `started` event is
//! checked against the settings the test knows (the wire carries a summary) and becomes them.

use serde_json::Value;
use shruti_core::{
    AmendmentNo, Answer, Board, Doubt, Event, EventKind, FieldId, Focus, Gap, Ignored,
    InternalFault, ItemId, LiveWords, Note, PartNo, Permille, Phrase, QuestionId, Readiness,
    RecogniserNo, Refused, SampleOffset, Samples, Seq, Settings, Source, Span, Spoken, Stretch,
    TimeMs, WordRange,
};
use shruti_serve::proto::events::started;
use shruti_serve::proto::v1 as wire;
use shruti_server::{CloseReason, DictationId, Refusal, Role, ServerMessage};

/// One thing from the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum In {
    Message(ServerMessage),
    Synced(u64),
    Refused(Refusal),
}

/// A `&'static str` for the core's names, which tests may leak.
fn named(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

fn u(value: &Value, key: &str) -> u64 {
    value[key]
        .as_u64()
        .unwrap_or_else(|| panic!("{key} in {value}"))
}

fn s<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("{key} in {value}"))
}

fn role_named(name: &str) -> Role {
    [Role::Speaker, Role::Editor, Role::Viewer]
        .into_iter()
        .find(|role| role.name() == name)
        .unwrap()
}

/// A JSON message of the hub.
pub fn json(value: &Value, known: &[Settings]) -> In {
    let message = match s(value, "kind") {
        "welcome" => ServerMessage::Welcome {
            dictation: DictationId::parse(s(value, "dictationId")).unwrap(),
            role: role_named(s(value, "role")),
            latest: Seq(u(value, "latestSeq")),
            lease: value["lease"].as_str().map(str::to_owned),
            next: value["nextPart"].as_u64().map(|part| {
                let part = PartNo(u32::try_from(part).unwrap());
                (part, SampleOffset(u(value, "nextPartStart")))
            }),
        },
        "event" => ServerMessage::Event(json_event(&value["event"], known)),
        "snapshot" => {
            let board = &value["board"];
            for key in ["items", "questions", "reading"] {
                assert_eq!(
                    board[key],
                    Value::Array(Vec::new()),
                    "the decoder reads empty boards"
                );
            }
            let focus = &board["focus"];
            ServerMessage::Snapshot {
                board: Box::new(Board::default()),
                focus: Focus {
                    field: focus["field"]
                        .as_str()
                        .map(|field| FieldId(field.to_owned())),
                    row: u32::try_from(u(focus, "row")).unwrap(),
                    only: focus["only"].as_bool().unwrap(),
                },
                latest: Seq(u(value, "latestSeq")),
            }
        }
        "answer" => ServerMessage::Answer {
            ask: u(value, "ask"),
            answer: json_answer(&value["answer"]),
        },
        "notAllowed" => ServerMessage::NotAllowed {
            ask: u(value, "ask"),
        },
        "live" => {
            let live = &value["live"];
            ServerMessage::Live(LiveWords {
                part: PartNo(u32::try_from(u(live, "part")).unwrap()),
                settled: Spoken::new(s(live, "settled").to_owned()),
                moving: Spoken::new(s(live, "moving").to_owned()),
            })
        }
        "note" => ServerMessage::Note(json_note(&value["note"])),
        "readiness" => ServerMessage::Readiness(Box::new(json_readiness(&value["readiness"]))),
        "closed" => ServerMessage::Closed(close_reason_named(s(value, "reason"))),
        "goAway" => ServerMessage::GoAway {
            retry_after_ms: u(value, "retryAfterMs"),
        },
        "synced" => return In::Synced(u(value, "ask")),
        "refusal" => return In::Refused(json_refusal(&value["refusal"])),
        other => panic!("the test decoder does not read {other} messages: {value}"),
    };
    In::Message(message)
}

fn json_readiness(value: &Value) -> Readiness {
    let numbers = |key: &str| -> Vec<u64> {
        value[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_u64().unwrap())
            .collect()
    };
    let parts = |key: &str| {
        numbers(key)
            .into_iter()
            .map(|n| PartNo(u32::try_from(n).unwrap()))
            .collect()
    };
    let items = |key: &str| numbers(key).into_iter().map(ItemId).collect();
    let run = |run: &Value| {
        (
            PartNo(u32::try_from(u(run, "first")).unwrap()),
            PartNo(u32::try_from(u(run, "last")).unwrap()),
        )
    };
    Readiness {
        questions: numbers("questions")
            .into_iter()
            .map(|n| QuestionId(u32::try_from(n).unwrap()))
            .collect(),
        to_confirm: items("toConfirm"),
        not_placed: value["notPlaced"]
            .as_array()
            .unwrap()
            .iter()
            .map(|span| shruti_json::shapes::read_span(span, "span").unwrap())
            .collect(),
        shown_not_placed: items("shownNotPlaced"),
        instructions: items("instructions"),
        not_heard: parts("notHeard"),
        missing: value["missing"]
            .as_array()
            .unwrap()
            .iter()
            .map(run)
            .collect(),
        being_heard: parts("beingHeard"),
        awaited: (!value["awaited"].is_null()).then(|| run(&value["awaited"])),
        broken: value["broken"].as_bool().unwrap(),
        ready: value["ready"].as_bool().unwrap(),
    }
}

fn proto_readiness(readiness: wire::Readiness) -> Readiness {
    let parts = |parts: Vec<u32>| parts.into_iter().map(PartNo).collect();
    let items = |items: Vec<u64>| items.into_iter().map(ItemId).collect();
    let run = |run: wire::PartRun| (PartNo(run.first), PartNo(run.last));
    let span = |span: wire::Span| {
        let source = match span.source.unwrap().kind.unwrap() {
            wire::source::Kind::Part(part) => Source::Part(PartNo(part)),
            wire::source::Kind::Amendment(number) => Source::Amendment(AmendmentNo(number)),
        };
        let words = span.words.unwrap();
        Span {
            source,
            words: WordRange {
                start: words.start,
                end: words.end,
            },
        }
    };
    Readiness {
        questions: readiness.questions.into_iter().map(QuestionId).collect(),
        to_confirm: items(readiness.to_confirm),
        not_placed: readiness.not_placed.into_iter().map(span).collect(),
        shown_not_placed: items(readiness.shown_not_placed),
        instructions: items(readiness.instructions),
        not_heard: parts(readiness.not_heard),
        missing: readiness.missing.into_iter().map(run).collect(),
        being_heard: parts(readiness.being_heard),
        awaited: readiness.awaited.map(run),
        broken: readiness.broken,
        ready: readiness.ready,
    }
}

fn close_reason_named(name: &str) -> CloseReason {
    match name {
        "left" => CloseReason::Left,
        "tooSlow" => CloseReason::TooSlow,
        "replaced" => CloseReason::Replaced,
        "revoked" => CloseReason::Revoked,
        "expired" => CloseReason::Expired,
        "journalFailed" => CloseReason::JournalFailed,
        "draining" => CloseReason::Draining,
        other => panic!("close reason {other}"),
    }
}

fn json_refusal(value: &Value) -> Refusal {
    match s(value, "kind") {
        "notAllowed" => Refusal::NotAllowed,
        "unknownProfile" => Refusal::UnknownProfile,
        "gone" => Refusal::Gone,
        "speakerPresent" => Refusal::SpeakerPresent,
        "overLimit" => Refusal::OverLimit {
            limit: named(s(value, "limit")),
        },
        "noId" => Refusal::NoId,
        "journalFailed" => Refusal::JournalFailed,
        "draining" => Refusal::Draining {
            retry_after_ms: u(value, "retryAfterMs"),
        },
        other => panic!("refusal {other}"),
    }
}

fn json_note(value: &Value) -> Note {
    let part = PartNo(u32::try_from(u(value, "part")).unwrap());
    match s(value, "kind") {
        "cutByEngine" => Note::CutByEngine {
            part,
            length: Samples(u(value, "length")),
        },
        "sendAgainFrom" => Note::SendAgainFrom {
            part,
            offset: Samples(u(value, "offset")),
        },
        other => panic!("note {other}"),
    }
}

fn json_answer(value: &Value) -> Answer {
    match s(value, "kind") {
        "taken" => Answer::Taken,
        "alreadyHad" => Answer::AlreadyHad,
        "ignored" => Answer::Ignored(match s(value, "why") {
            "unknownWish" => Ignored::UnknownWish,
            "lateAnswer" => Ignored::LateAnswer,
            _ => Ignored::WrongKind,
        }),
        "refused" => Answer::Refused(json_refused(&value["why"])),
        "fault" => Answer::Fault(InternalFault {
            rule: named(s(value, "rule")),
        }),
        other => panic!("answer {other}"),
    }
}

fn json_refused(value: &Value) -> Refused {
    match s(value, "kind") {
        "finished" => Refused::Finished,
        "stopping" => Refused::Stopping,
        "paused" => Refused::Paused,
        "gap" => Refused::Gap {
            expected: Samples(u(value, "expected")),
        },
        "pastCut" => Refused::PastCut,
        "overLimit" => Refused::OverLimit {
            limit: named(s(value, "limit")),
        },
        "conflict" => Refused::Conflict {
            rule: named(s(value, "rule")),
        },
        "unknownPart" => Refused::UnknownPart,
        "unknownQuestion" => Refused::UnknownQuestion,
        "unknownLanguage" => Refused::UnknownLanguage,
        "unknownField" => Refused::UnknownField,
        "nothingToUndo" => Refused::NothingToUndo,
        other => panic!("refused {other}"),
    }
}

fn json_event(value: &Value, known: &[Settings]) -> Event {
    let kind = match s(value, "kind") {
        "started" => {
            let settings = known
                .iter()
                .find(|settings| shruti_json::settings_json(settings) == value["settings"])
                .expect("a started event with settings the test knows");
            EventKind::Started(Box::new(settings.clone()))
        }
        "phrase" => EventKind::Phrase(Box::new(json_phrase(&value["phrase"]))),
        "focusSet" => {
            let focus = &value["focus"];
            EventKind::FocusSet(Focus {
                field: focus["field"]
                    .as_str()
                    .map(|field| FieldId(field.to_owned())),
                row: u32::try_from(u(focus, "row")).unwrap(),
                only: focus["only"].as_bool().unwrap(),
            })
        }
        "rebuilt" => EventKind::Rebuilt {
            epoch: shruti_core::Epoch(u32::try_from(u(value, "epoch")).unwrap()),
        },
        "stopping" => EventKind::Stopping {
            next_part: PartNo(u32::try_from(u(value, "nextPart")).unwrap()),
        },
        "finished" => EventKind::Finished {
            phrases: u32::try_from(u(value, "phrases")).unwrap(),
            revision: shruti_core::Revision(u(value, "revision")),
        },
        other => panic!("the test decoder does not read {other} events"),
    };
    Event {
        seq: Seq(u(value, "seq")),
        at: TimeMs(u(value, "at")),
        kind,
    }
}

fn stretches(value: &Value) -> Vec<(u64, u64)> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|stretch| (u(stretch, "from"), u(stretch, "to")))
        .collect()
}

fn json_phrase(value: &Value) -> Phrase {
    let doubt = &value["doubt"];
    let flag = |key: &str| doubt[key].as_bool().unwrap();
    Phrase {
        part: PartNo(u32::try_from(u(value, "part")).unwrap()),
        start: SampleOffset(u(value, "start")),
        length: Samples(u(value, "length")),
        text: Spoken::new(s(value, "text").to_owned()),
        language: s(value, "language").to_owned(),
        recogniser: RecogniserNo(u16::try_from(u(value, "recogniser")).unwrap()),
        confidence: value["confidence"]
            .as_u64()
            .map(|confidence| Permille::new(u16::try_from(confidence).unwrap()).unwrap()),
        doubt: Doubt {
            provisional: flag("provisional"),
            low_confidence: flag("lowConfidence"),
            unchecked: flag("unchecked"),
            disputed: flag("disputed"),
            unasked: flag("unasked"),
        },
        gaps: stretches(&value["gaps"])
            .into_iter()
            .map(|(from, to)| Gap {
                from: SampleOffset(from),
                to: SampleOffset(to),
            })
            .collect(),
        times: stretches(&value["times"])
            .into_iter()
            .map(|(from, to)| Stretch {
                from: SampleOffset(from),
                to: SampleOffset(to),
            })
            .collect(),
        from_unvoiced: value["fromUnvoiced"].as_bool().unwrap_or(false),
    }
}

/// A protobuf envelope of the hub.
pub fn proto(envelope: wire::ServerEnvelope, known: &[Settings]) -> In {
    use wire::server_envelope::Message as M;
    let message = match envelope.message.expect("an envelope with a message") {
        M::Welcome(welcome) => ServerMessage::Welcome {
            dictation: DictationId::parse(&welcome.dictation_id).unwrap(),
            role: proto_role(welcome.role),
            latest: Seq(welcome.latest_seq),
            lease: None,
            next: None,
        },
        M::Event(event) => ServerMessage::Event(proto_event(event, known)),
        M::Snapshot(snapshot) => {
            assert!(snapshot.items.is_empty() && snapshot.questions.is_empty());
            assert!(
                snapshot.reading.is_empty(),
                "the decoder reads empty boards"
            );
            let focus = snapshot.focus.unwrap_or_default();
            ServerMessage::Snapshot {
                board: Box::new(Board::default()),
                focus: Focus {
                    field: focus.field.map(FieldId),
                    row: focus.row,
                    only: focus.only,
                },
                latest: Seq(snapshot.latest_seq),
            }
        }
        M::Answer(answer) => ServerMessage::Answer {
            ask: answer.ask,
            answer: proto_answer(answer.kind.expect("an answer's kind")),
        },
        M::NotAllowed(not_allowed) => ServerMessage::NotAllowed {
            ask: not_allowed.ask,
        },
        M::Live(live) => ServerMessage::Live(LiveWords {
            part: PartNo(live.part),
            settled: Spoken::new(live.settled),
            moving: Spoken::new(live.moving),
        }),
        M::Note(note) => ServerMessage::Note(match note.kind.expect("a note's kind") {
            wire::note::Kind::CutByEngine(cut) => Note::CutByEngine {
                part: PartNo(cut.part),
                length: Samples(cut.length),
            },
            wire::note::Kind::SendAgainFrom(again) => Note::SendAgainFrom {
                part: PartNo(again.part),
                offset: Samples(again.offset),
            },
        }),
        M::Closed(closed) => ServerMessage::Closed(proto_close_reason(closed.reason)),
        M::GoAway(away) => ServerMessage::GoAway {
            retry_after_ms: away.retry_after_ms,
        },
        M::HandingOver(handing) => ServerMessage::HandingOver {
            wait_ms: handing.wait_ms,
        },
        M::Readiness(readiness) => ServerMessage::Readiness(Box::new(proto_readiness(readiness))),
        M::Synced(synced) => return In::Synced(synced.ask),
        M::Refusal(refusal) => return In::Refused(proto_refusal(&refusal)),
        M::Failure(failure) => panic!("the test decoder does not read failures: {failure:?}"),
    };
    In::Message(message)
}

fn proto_role(role: i32) -> Role {
    match wire::Role::try_from(role).unwrap() {
        wire::Role::Speaker => Role::Speaker,
        wire::Role::Editor => Role::Editor,
        wire::Role::Viewer => Role::Viewer,
        wire::Role::Unspecified => panic!("unspecified role"),
    }
}

fn proto_close_reason(reason: i32) -> CloseReason {
    match wire::CloseReason::try_from(reason).unwrap() {
        wire::CloseReason::Left => CloseReason::Left,
        wire::CloseReason::TooSlow => CloseReason::TooSlow,
        wire::CloseReason::Replaced => CloseReason::Replaced,
        wire::CloseReason::Revoked => CloseReason::Revoked,
        wire::CloseReason::Expired => CloseReason::Expired,
        wire::CloseReason::JournalFailed => CloseReason::JournalFailed,
        wire::CloseReason::Draining => CloseReason::Draining,
        wire::CloseReason::Unspecified => panic!("unspecified close reason"),
    }
}

fn proto_refusal(refusal: &wire::Refusal) -> Refusal {
    match wire::RefusalKind::try_from(refusal.kind).unwrap() {
        wire::RefusalKind::NotAllowed => Refusal::NotAllowed,
        wire::RefusalKind::UnknownProfile => Refusal::UnknownProfile,
        wire::RefusalKind::Gone => Refusal::Gone,
        wire::RefusalKind::SpeakerPresent => Refusal::SpeakerPresent,
        wire::RefusalKind::OverLimit => Refusal::OverLimit {
            limit: named(&refusal.limit),
        },
        wire::RefusalKind::NoId => Refusal::NoId,
        wire::RefusalKind::JournalFailed => Refusal::JournalFailed,
        wire::RefusalKind::Draining => Refusal::Draining {
            retry_after_ms: refusal.retry_after_ms,
        },
        wire::RefusalKind::Unspecified => panic!("unspecified refusal"),
    }
}

fn proto_answer(kind: wire::command_answer::Kind) -> Answer {
    use wire::command_answer::Kind as K;
    match kind {
        K::Taken(_) => Answer::Taken,
        K::AlreadyHad(_) => Answer::AlreadyHad,
        K::Fault(fault) => Answer::Fault(InternalFault {
            rule: named(&fault.rule),
        }),
        K::Ignored(_) => Answer::Ignored(Ignored::WrongKind),
        K::Refused(refused) => Answer::Refused(proto_refused(&refused)),
    }
}

fn proto_refused(refused: &wire::CommandRefused) -> Refused {
    use wire::RefusedKind as K;
    match K::try_from(refused.kind).unwrap() {
        K::Finished => Refused::Finished,
        K::Stopping => Refused::Stopping,
        K::Paused => Refused::Paused,
        K::Gap => Refused::Gap {
            expected: Samples(refused.expected),
        },
        K::PastCut => Refused::PastCut,
        K::OverLimit => Refused::OverLimit {
            limit: named(&refused.limit),
        },
        K::Conflict => Refused::Conflict {
            rule: named(&refused.rule),
        },
        K::UnknownPart => Refused::UnknownPart,
        K::UnknownQuestion => Refused::UnknownQuestion,
        K::UnknownLanguage => Refused::UnknownLanguage,
        K::UnknownField => Refused::UnknownField,
        K::NothingToUndo => Refused::NothingToUndo,
        K::BadField => Refused::BadField,
        K::Unspecified => panic!("unspecified refusal"),
    }
}

fn proto_event(event: wire::Event, known: &[Settings]) -> Event {
    use wire::event::Kind as K;
    let kind = match event.kind.expect("an event's kind") {
        K::Started(summary) => {
            let settings = known
                .iter()
                .find(|settings| started(settings) == summary)
                .expect("a started event with settings the test knows");
            EventKind::Started(Box::new(settings.clone()))
        }
        K::Phrase(phrase) => EventKind::Phrase(Box::new(proto_phrase(phrase))),
        K::FocusSet(focus) => EventKind::FocusSet(Focus {
            field: focus.field.map(FieldId),
            row: focus.row,
            only: focus.only,
        }),
        K::Stopping(stopping) => EventKind::Stopping {
            next_part: PartNo(stopping.next_part),
        },
        K::Finished(finished) => EventKind::Finished {
            phrases: finished.phrases,
            revision: shruti_core::Revision(finished.revision),
        },
        other => panic!("the test decoder does not read {other:?}"),
    };
    Event {
        seq: Seq(event.seq),
        at: TimeMs(event.at_ms),
        kind,
    }
}

fn proto_phrase(phrase: wire::Phrase) -> Phrase {
    let doubt = phrase.doubt.unwrap_or_default();
    Phrase {
        part: PartNo(phrase.part),
        start: SampleOffset(phrase.start),
        length: Samples(phrase.length),
        text: Spoken::new(phrase.text),
        language: phrase.language,
        recogniser: RecogniserNo(u16::try_from(phrase.recogniser).unwrap()),
        confidence: phrase
            .confidence
            .map(|confidence| Permille::new(u16::try_from(confidence).unwrap()).unwrap()),
        doubt: Doubt {
            provisional: doubt.provisional,
            low_confidence: doubt.low_confidence,
            unchecked: doubt.unchecked,
            disputed: doubt.disputed,
            unasked: doubt.unasked,
        },
        gaps: phrase
            .gaps
            .iter()
            .map(|gap| Gap {
                from: SampleOffset(gap.from),
                to: SampleOffset(gap.to),
            })
            .collect(),
        times: phrase
            .times
            .iter()
            .map(|time| Stretch {
                from: SampleOffset(time.from),
                to: SampleOffset(time.to),
            })
            .collect(),
        from_unvoiced: phrase.from_unvoiced,
    }
}
