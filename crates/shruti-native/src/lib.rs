//! # shruti-native
//!
//! Native speech runtimes behind `shruti_hear::Recognise`, in a supervised worker process, so a
//! crash, abort or hang inside C or C++ comes back as a failure and the worker is started again.
//!
//! - [`NativeRecogniser`] is the host's side: it starts the worker, sends each clip over a small
//!   binary [`protocol`] on the worker's stdin and stdout, keeps the deadline, and replaces a
//!   worker that crashes, aborts, hangs or breaks the protocol, within a restart budget
//!   ([`Supervision`]).
//! - The worker binary `shruti-native-worker` hosts the engines, each behind a cargo feature:
//!   `sherpa` (sherpa-onnx), `whisper` (whisper.cpp), `onnx` (ONNX Runtime directly), `tflite`
//!   (LiteRT, the TensorFlow Lite runtime, loaded at run time). Without a feature it is built with
//!   no engine and refuses to start.
//! - `shruti-fake-worker` speaks the protocol with no model and misbehaves on purpose, for tests.
//!
//! See `docs/native.md` for how it works and `docs/models.md` for the models.
//!
//! This file is the table of contents of the public API.

// Without `tflite` the crate has no `unsafe` at all; with it, only `worker/engines/litert.rs`
// calls into the LiteRT C library (deviation DEV-004); the workspace denies it elsewhere.
#![cfg_attr(not(feature = "tflite"), forbid(unsafe_code))]

mod process;
pub mod protocol;
mod restarts;
mod supervise;
pub mod wire;
#[doc(hidden)]
pub mod worker;

pub use process::WorkerCommand;
pub use restarts::Supervision;
pub use supervise::{NativeRecogniser, WorkerCounts};
