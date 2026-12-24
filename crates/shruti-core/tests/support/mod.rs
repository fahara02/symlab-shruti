//! Shared by the guarantee files and the simulator: settings to start from, a client that
//! speaks parts, a seeded random source, the checks every step must pass, and the simulated
//! world of recognisers, placer and person.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions
)]
#![allow(
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    missing_docs,
    unused_results
)]
#![allow(clippy::wildcard_enum_match_arm, clippy::field_reassign_with_default)]
#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::print_stdout
)]

pub mod checks;
pub mod rng;
pub mod setup;
pub mod swarm;
pub mod world;
