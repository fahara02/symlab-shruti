//! # shruti-node
//!
//! The dictation of `shruti-core` as a native Node.js addon, built with napi-rs. It is a thin
//! edge over [`shruti_engine_json::Engine`], the same engine the WebAssembly package wraps, so
//! both packages give the same JSON for the same commands, byte for byte. JSON in, JSON out;
//! sound goes in as an `Int16Array` read in place, without a copy at the edge.
//!
//! The npm package `@fhr-den/symlab-shruti-node` wraps the class of `bindings` in the same
//! JavaScript API as `@fhr-den/symlab-shruti`, so switching is one import.

pub mod bindings;
