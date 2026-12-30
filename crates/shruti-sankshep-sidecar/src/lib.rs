//! # shruti-sankshep-sidecar
//!
//! Sankshep is Shruti's optional compressed sound path, off by default and gated: on a weak link
//! a browser may send a part as Opus packets instead of 16-bit PCM. This crate is what the hub
//! needs for it, with no C in the hub:
//!
//! - [`Decoder`]: the hub's side of the decoder sidecar, a separate process that decodes a part's
//!   packets with a pinned libopus. It starts the sidecar, keeps each part's deadline, and
//!   replaces a sidecar that crashes, hangs or breaks the protocol, within a restart budget
//!   ([`DecoderSettings`]). [`Decode`] lets a test put a fake in its place.
//! - [`wire`]: the sidecar's protocol on its stdin and stdout.
//! - [`ogg`]: the Ogg file a part's packets are kept in, unchanged, and their digest
//!   (`compressedSha256`).
//! - [`fake`]: the fake codec every Sankshep test shares.
//! - The binaries: `shruti-sankshep-sidecar`, the real decoder (feature `libopus`; without it the
//!   binary refuses to start), and `shruti-sankshep-fake`, which speaks the protocol with the
//!   fake codec and misbehaves on purpose, for tests.
//!
//! See `docs/sankshep.md`. This file is the table of contents of the public API.

#![forbid(unsafe_code)]

pub mod fake;
pub mod ogg;
mod process;
mod supervise;
pub mod wire;

pub use process::SidecarCommand;
pub use supervise::{Decode, DecodeError, Decoder, DecoderCounts, DecoderSettings, Part};
