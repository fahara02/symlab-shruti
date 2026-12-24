//! Rule: the proto file `crates/shruti-serve` builds from is the same, byte for byte, as the
//! published copy at `proto/shruti/v1/shruti.proto`. The crate carries its own copy so it can be
//! packaged; this check keeps the two from drifting apart.

use std::path::Path;

use crate::breach::Breach;

/// The title of this rule in reports.
pub const RULE: &str = "proto copy: the server crate's proto is the published one";
/// The published proto, from the workspace root.
const PUBLISHED: &str = "proto/shruti/v1/shruti.proto";
/// The server crate's copy, from the workspace root.
const CRATE_COPY: &str = "crates/shruti-serve/proto/shruti/v1/shruti.proto";

/// A breach when the two differ or one cannot be read.
pub fn breaches(root: &Path) -> Vec<Breach> {
    let published = std::fs::read(root.join(PUBLISHED));
    let copy = std::fs::read(root.join(CRATE_COPY));
    match (published, copy) {
        (Ok(published), Ok(copy)) if published == copy => Vec::new(),
        (Ok(_), Ok(_)) => vec![Breach::in_file(
            CRATE_COPY,
            format!("differs from {PUBLISHED}; copy the published file over it"),
        )],
        (Err(_), _) => vec![Breach::in_file(PUBLISHED, "cannot be read".to_owned())],
        (_, Err(_)) => vec![Breach::in_file(CRATE_COPY, "cannot be read".to_owned())],
    }
}
