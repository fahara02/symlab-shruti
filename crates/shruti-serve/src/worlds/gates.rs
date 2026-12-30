//! The gates in front of a dictation's recognisers: the live pass's kill switch, and what a
//! part without speech-like sound is answered.

use std::sync::Arc;

use shruti_hear::{HearFailure, Heard, HeardTimed, Recognise, Request};

use crate::metrics::Metrics;

/// The live recogniser behind the kill switch: while the live pass is stopped it answers at
/// once that its budget is spent, sending nothing; the record path never passes here.
pub(super) struct LiveGate {
    pub(super) inner: Box<dyn Recognise + Send>,
    pub(super) metrics: Arc<Metrics>,
}

impl Recognise for LiveGate {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        if self.metrics.live_stopped() {
            return Err(HearFailure::BudgetSpent);
        }
        self.inner.hear(request)
    }

    fn hear_keyed(&mut self, request: &Request<'_>, key: u64) -> Result<HeardTimed, HearFailure> {
        if self.metrics.live_stopped() {
            return Err(HearFailure::BudgetSpent);
        }
        self.inner.hear_keyed(request, key)
    }
}

/// A 20 ms frame at 16 kHz.
const FRAME_SAMPLES: usize = 320;
/// The mean sample size from which a frame counts as speech-like (quiet speech with the
/// browser's gain off is still well above it in its voiced frames).
const FRAME_VOICE_LEVEL: u64 = 200;

/// Whether a clip is near-silent: fewer than one frame in twenty speech-like. Judged by frames,
/// not by the clip's mean, so quiet real speech is not taken for silence.
pub(super) fn quiet(sound: &[i16]) -> bool {
    let mut frames = 0_usize;
    let mut voiced = 0_usize;
    for frame in sound.chunks(FRAME_SAMPLES) {
        frames = frames.saturating_add(1);
        let sum = frame.iter().fold(0_u64, |sum, sample| {
            sum.saturating_add(u64::from(sample.unsigned_abs()))
        });
        let count = u64::try_from(frame.len()).unwrap_or(u64::MAX).max(1);
        if sum.checked_div(count).unwrap_or(0) >= FRAME_VOICE_LEVEL {
            voiced = voiced.saturating_add(1);
        }
    }
    voiced.saturating_mul(20) < frames
}

/// The answer for a part with no speech-like sound, given without asking any recogniser.
pub(super) fn silent_answer() -> HeardTimed {
    HeardTimed {
        heard: Heard {
            text: shruti_core::Spoken::new(String::new()),
            confidence: None,
        },
        times: Vec::new(),
        provisional: false,
    }
}
