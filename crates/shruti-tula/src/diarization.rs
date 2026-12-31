//! The diarization error rate (DER), beside the word error rate: how much of the reference
//! speech a diarization gives to nobody, to too many or to the wrong speaker, with Kantha's own
//! scoring (`kantha-core`; cargo feature `kantha`). Whole samples, the exact one-to-one mapping
//! of speakers, a collar around reference boundaries, optional skipping of overlapped speech,
//! and one rounding, half up, as `werPermille`. The JavaScript port (`npm/shruti-tula`) gives
//! the same numbers on the same vectors (`tests/der/vectors.json`).
//!
//! ```
//! use shruti_tula::diarization::{DerSettings, der_of_rttm};
//! let reference = "SPEAKER talk 1 0 1 <NA> <NA> interviewer <NA> <NA>\n";
//! let hypothesis = "SPEAKER talk 1 0 0.75 <NA> <NA> S1 <NA> <NA>\n";
//! let scored = der_of_rttm((reference, hypothesis), Some("talk"), 16_000, DerSettings::default());
//! assert_eq!(scored.unwrap().permille(), Some(250));
//! ```

use std::fmt;

pub use kantha_core::{
    Der, DerSettings, Label, RttmError, RttmProblem, ScoreError, Segment, der, parse_rttm,
    seconds_to_samples,
};

/// Why two RTTM texts could not be scored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DerFailure {
    /// The reference could not be read.
    Reference(RttmError),
    /// The hypothesis could not be read.
    Hypothesis(RttmError),
    /// The segments could not be scored.
    Score(ScoreError),
}

impl fmt::Display for DerFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DerFailure::Reference(error) => {
                write!(
                    formatter,
                    "reference line {}: {:?}",
                    error.line, error.problem
                )
            }
            DerFailure::Hypothesis(error) => {
                write!(
                    formatter,
                    "hypothesis line {}: {:?}",
                    error.line, error.problem
                )
            }
            DerFailure::Score(error) => write!(formatter, "not scored: {error:?}"),
        }
    }
}

impl std::error::Error for DerFailure {}

/// Scores a hypothesis RTTM against a reference RTTM, both read at `sample_rate`; with `file`,
/// only that file's lines of each.
///
/// # Errors
///
/// The first line of either text that cannot be read, or why the segments cannot be scored.
pub fn der_of_rttm(
    (reference, hypothesis): (&str, &str),
    file: Option<&str>,
    sample_rate: u32,
    settings: DerSettings,
) -> Result<Der, DerFailure> {
    let reference = parse_rttm(reference, file, sample_rate).map_err(DerFailure::Reference)?;
    let hypothesis = parse_rttm(hypothesis, file, sample_rate).map_err(DerFailure::Hypothesis)?;
    der(&reference, &hypothesis, settings).map_err(DerFailure::Score)
}
