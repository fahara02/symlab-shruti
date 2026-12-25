//! # shruti-core
//!
//! A dictation as a pure state machine. Commands come in, each with its moment; a step comes
//! out with numbered events, wishes for the world outside (hear this, read live words, place
//! the words), live words, notes and the faults met on the way. The core has no clock, thread,
//! input or output, and no dependency: the same commands give the same bytes, everywhere.
//!
//! This file is the table of contents of the public API.
//!
//! ```
//! use shruti_core::*;
//! let mut draft = SettingsDraft::default();
//! draft.language = "en".to_owned();
//! draft.languages.push(LanguageDraft::new("en", &[Script::Latin]));
//! draft.recognisers.push(RecogniserDraft::new("local"));
//! draft.layout.fields.push(FieldDraft::plain("notes"));
//! let settings = Settings::check(&draft).expect("valid settings");
//! let (mut dictation, _) = Dictation::start(settings, TimeMs(0));
//! let (part, part_start, offset) = (PartNo(0), SampleOffset(0), Samples(0));
//! let frame = Frame { part, part_start, offset, pcm: vec![0; 1600] };
//! assert_eq!(dictation.step(TimeMs(100), &Command::Sound(frame)).answer, Answer::Taken);
//! ```

//! ## Fixed when it compiles
//!
//! covers: REQ-TYPE-001, REQ-TYPE-002, REQ-TYPE-003
//!
//! A dictation starts only from checked settings, never from a draft:
//!
//! ```compile_fail
//! let draft = shruti_core::SettingsDraft::default();
//! let _ = shruti_core::Dictation::start(draft, shruti_core::TimeMs(0));
//! ```
//!
//! Checked settings cannot be made by hand, only by `Settings::check`:
//!
//! ```compile_fail
//! let _ = shruti_core::Settings { sample_rate: shruti_core::SampleRate(16_000) };
//! ```
//!
//! Units do not mix: a sample offset is not a moment, a part is not an event number:
//!
//! ```compile_fail
//! let _: shruti_core::TimeMs = shruti_core::SampleOffset(5);
//! ```
//!
//! ```compile_fail
//! let _: shruti_core::Seq = shruti_core::PartNo(1);
//! ```
//!
//! A placer gives spans, never text:
//!
//! ```compile_fail
//! let _ = shruti_core::ProposedItem {
//!     keep: None,
//!     place: shruti_core::Place::NotPlaced,
//!     certainty: shruti_core::Certainty::Certain,
//!     spans: Vec::new(),
//!     text: String::from("words the placer made up"),
//! };
//! ```

#![forbid(unsafe_code)]

mod base;
mod dictation;
mod encoding;
mod model;
mod placement;
mod recognition;
mod sound;

pub use base::clip::Clip;
pub use base::fault::{InternalFault, ensure};
pub use base::spoken::Spoken;
pub use base::units::{
    AmendmentNo, DurationMs, Epoch, ItemId, PartNo, Permille, QuestionId, RecogniserNo, Revision,
    SampleOffset, SampleRate, Samples, Seq, TimeMs, WishId,
};
pub use dictation::changes::{BoardChanges, BoardSince};
pub use dictation::durable::Durable;
pub use dictation::history::{Happened, HistoryEntry, history};
pub use dictation::machine::Dictation;
pub use dictation::readiness::Readiness;
pub use encoding::reader::{Decode, DecodeError, Decoder};
pub use encoding::writer::{ENCODING_VERSION, Encode, Encoder, fnv1a};
pub use model::answer::{Proposal, ProposedItem, WishAnswer, WishFailed, WordTime};
pub use model::command::{Command, Focus, Frame};
pub use model::defaults;
pub use model::event::{Event, EventKind, decode_events};
pub use model::form::{CommandPattern, Form, ProposedForm, Rule, VoiceCommand};
pub use model::grammar::data::CODES as GRAMMAR_CODES;
pub use model::grammar::{Grammar, GrammarDraft, HeadDirection, WordClass};
pub use model::item::{Certainty, Change, Item, Owner, Place, Placement};
pub use model::language::{Language, LanguageDraft, normal_form};
pub use model::layout::{FieldDraft, FieldId, FieldShape, Layout, LayoutDraft};
pub use model::limits::LimitsDraft;
pub use model::outcome::{Answer, AnswerFault, Failure, Ignored, PlacementFault, Refused};
pub use model::pattern::Matched;
pub use model::phrase::{Doubt, Gap, Missing, NotHeard, NotHeardReason, Phrase, Stretch};
pub use model::problem::SettingsProblem;
pub use model::question::{Question, QuestionKind, Reply};
pub use model::recogniser::{Recogniser, RecogniserDraft};
pub use model::script::Script;
pub use model::settings::{Settings, SettingsDraft};
pub use model::step::{LiveWords, Note, Step};
pub use model::unmade::{NotCarriedOut, UnmadeChange};
pub use model::wish::{HearWish, LiveWish, PlaceWish, Wish};
pub use model::words::{Source, Span, WordRange};
pub use placement::accounting::Tally;
pub use placement::board::{Board, ChangedReading, WordKey};
pub use placement::items::Items;
pub use placement::joining::{AfterTyped, Evidence, JOIN_PAUSE_MS, Join, JoinReason, Joint};
pub use placement::marks::{Marked, Marks};
pub use placement::reading::SpokenPlace;
pub use placement::sources::{SourceText, Sources, WordState};
