//! # shruti-server
//!
//! The server core of Symlab Shruti, with no transport of its own. A [`Hub`] runs dictations for
//! clients that attach with roles; any server hooks a transport (gRPC, WebSocket, server-sent
//! events with HTTP, plain HTTP) in through a [`Session`]: send a [`ClientMessage`], pull
//! [`ServerMessage`]s from a bounded queue that never makes the dictation wait.
//!
//! - [`Hub`]: opens a dictation from one of the host's [`Profile`]s with the recognisers the host's
//!   [`Worlds`] make, gives it an id from an [`IdSource`], lets several clients attach, takes
//!   their commands one step at a time, writes each step's events to the [`Journal`] before any
//!   client sees them, resumes a client after the events it has, holds the limits over all
//!   dictations ([`HubSettings`]), ends a dictation with no client for `resume_seconds` and
//!   deletes its journal, and on start rebuilds what the journal still holds ([`Recovery`]).
//!   Before a stop it drains ([`Hub::drain`]): no new session, and every session ends with
//!   `goAway`, so its client comes back to the next start.
//! - [`Role`] and [`Authorise`]: a speaker sends sound (one at a time), an editor the person's
//!   commands, a viewer only reads; the host's hook is asked for every attach and every message.
//!   With no hook, [`DenyAll`].
//! - [`Observe`]: the host's watcher, for monitoring: every call's steps, sessions by role,
//!   sessions closed as too slow. With none, [`Unobserved`].
//! - [`contract`]: the suite every transport runs, so all behave alike.
//!
//! ```
//! use shruti_core::Seq;
//! use shruti_server::contract::fixture::{Fixture, PROFILE, hub_settings, say};
//! use shruti_server::{Caller, Role, ServerMessage};
//!
//! let fixture = Fixture::new(hub_settings()).expect("settings in range");
//! fixture.access.allow("someone", Role::Speaker);
//! let speaker = fixture.hub.open(&Caller::new("someone"), PROFILE, Role::Speaker).expect("open");
//! say(&speaker, 0).expect("taken");
//! let messages = speaker.pull_all();
//! assert!(matches!(messages.first(), Some(ServerMessage::Welcome { latest: Seq(1), .. })));
//! ```
//!
//! This file is the table of contents of the public API.

#![forbid(unsafe_code)]

mod clock;
mod commits;
#[cfg(feature = "contract")]
pub mod contract;
mod drain;
mod hub;
mod id;
pub mod journal;
mod message;
mod news;
mod observe;
mod outbox;
mod recovery;
mod role;
mod room;
mod session;
mod settings;
mod speakers;

pub use clock::{SharedClock, WallClock};
pub use commits::{
    DictationStatus, Lost, NOTE_KEY_BYTES_MAX, NOTE_VALUE_BYTES_MAX, NOTES_MAX, PULL_EVENTS_MAX,
};
pub use hub::{Hub, HubParts, Worlds};
#[cfg(feature = "random-ids")]
pub use id::RandomIds;
pub use id::{CountingIds, DictationId, ID_CHARS_MAX, IdSource};
#[cfg(feature = "file-journal")]
pub use journal::file::FileJournal;
pub use journal::{Beside, Journal, JournalError, MemoryJournal, Record};
pub use message::{
    ClientCommand, ClientMessage, CloseReason, Hello, JoinOptions, Refusal, SendError,
    ServerMessage,
};
pub use news::Waker;
pub use observe::{Observe, Observed, Unobserved};
pub use outbox::Notify;
pub use recovery::{Recovery, RecoveryFault};
pub use role::{Ask, Authorise, Caller, DenyAll, Role};
pub use room::HANDOVER_WAIT_MS;
pub use session::Session;
pub use settings::{CuttingHints, Description, HubSettings, Profile, ProfileDescription, Takeover};
pub use speakers::{Delivered, Person, Speakers, WeakHub, WordTurn};
