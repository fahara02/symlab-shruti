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
//! let frame = Frame { part: PartNo(0), part_start: SampleOffset(0), offset: Samples(0), pcm: vec![0; 1600] };
//! assert_eq!(dictation.step(TimeMs(100), &Command::Sound(frame)).answer, Answer::Taken);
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
pub use base::fault::{ensure, InternalFault};
pub use base::spoken::Spoken;
pub use base::units::{
    AmendmentNo, DurationMs, Epoch, ItemId, PartNo, Permille, QuestionId, RecogniserNo, Revision,
    SampleOffset, SampleRate, Samples, Seq, TimeMs, WishId,
};
pub use dictation::durable::Durable;
pub use dictation::machine::Dictation;
pub use encoding::writer::{fnv1a, Encode, Encoder, ENCODING_VERSION};
pub use model::answer::{Proposal, ProposedItem, WishAnswer, WishFailed};
pub use model::command::{Command, Focus, Frame};
pub use model::defaults;
pub use model::event::{Event, EventKind};
pub use model::item::{Certainty, Change, Item, Owner, Place, Placement};
pub use model::language::LanguageDraft;
pub use model::layout::{FieldDraft, FieldId, LayoutDraft};
pub use model::limits::LimitsDraft;
pub use model::outcome::{AnswerFault, Answer, Failure, Ignored, PlacementFault, Refused};
pub use model::phrase::{Doubt, Gap, Missing, NotHeard, NotHeardReason, Phrase};
pub use model::problem::SettingsProblem;
pub use model::question::{Question, QuestionKind, Reply};
pub use model::recogniser::RecogniserDraft;
pub use model::script::Script;
pub use model::settings::{Settings, SettingsDraft};
pub use model::step::{LiveWords, Note, Step};
pub use model::wish::{HearWish, LiveWish, PlaceWish, Wish};
pub use model::words::{Source, Span, WordRange};
pub use placement::accounting::Tally;
pub use placement::board::Board;
pub use placement::items::Items;
pub use placement::sources::{SourceText, Sources, WordState};
