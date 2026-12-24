//! Silero VAD on ONNX Runtime directly, through ort: the model gives the probability of speech
//! for each window of sound, and stretches of speech are made from them as its authors do
//! (a start above the threshold, an end after enough sound below a lower one). The crate's
//! safe API does the FFI; this file holds no `unsafe`.

use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use shruti_core::{Permille, Spoken};

use crate::protocol::{DetectJob, HearJob, JobFailure, SpeechSpan};
use crate::worker::Engine;
use crate::worker::arguments::Arguments;
use crate::worker::engines::{LoadError, existing_file, threads};
use crate::worker::pcm::to_float;

/// A probability from this up is speech: the authors' default.
const THRESHOLD: f32 = 0.5;

/// Below this, speech has stopped: the authors' default of the threshold less 0.15.
const STOP_THRESHOLD: f32 = 0.35;

/// Silence that ends a stretch of speech, in milliseconds.
const SILENCE_MS: u64 = 100;

/// The shortest stretch of speech, in milliseconds.
const SPEECH_MS_MIN: u64 = 250;

/// Sound kept on both sides of a stretch, in milliseconds.
const PAD_MS: u64 = 30;

/// Numbers in the model's state, per layer.
const STATE_SIZE: usize = 2 * 128;

/// Milliseconds in a second.
const MS_PER_SECOND: u64 = 1000;

/// The window and the context before it, in samples, at the two rates Silero takes.
const fn shape_at(sample_rate: u32) -> Option<(usize, usize)> {
    match sample_rate {
        16_000 => Some((512, 64)),
        8_000 => Some((256, 32)),
        _ => None,
    }
}

/// ONNX Runtime, loaded from where `ORT_DYLIB_PATH` says, else by its name from the system. The
/// library is checked to exist first: ort ends the process when it cannot load it.
fn environment(_arguments: &Arguments) -> Result<Environment, LoadError> {
    let named = std::env::var_os("ORT_DYLIB_PATH").filter(|path| !path.is_empty());
    if named.is_some_and(|path| !std::path::Path::new(&path).is_file()) {
        return Err(LoadError::NoFile("ORT_DYLIB_PATH"));
    }
    ort::init()
        .with_name("shruti-worker")
        .build()
        .map_err(|_| LoadError::Refused("ONNX Runtime"))
}

/// Silero VAD on ort.
pub struct SileroDetector {
    session: Session,
    _environment: Environment,
}

impl SileroDetector {
    /// Loads the Silero model of `--model`.
    pub fn load(arguments: &Arguments) -> Result<SileroDetector, LoadError> {
        let model = existing_file(arguments, "model")?;
        let count = usize::try_from(threads(arguments)?).unwrap_or(1);
        let environment = environment(arguments)?;
        let session = Session::builder(&environment)
            .map_err(|_| LoadError::Refused("ONNX Runtime session"))?
            .with_intra_threads(count)
            .map_err(|_| LoadError::Refused("thread count"))?
            .commit_from_file(model)
            .map_err(|_| LoadError::Refused("Silero model"))?;
        Ok(SileroDetector {
            session,
            _environment: environment,
        })
    }

    /// The probability of speech for each window of a clip.
    fn probabilities(&mut self, job: &DetectJob) -> Result<Vec<f32>, JobFailure> {
        let (window, context) = shape_at(job.sample_rate.0).ok_or(JobFailure::Refused)?;
        let samples = to_float(&job.pcm);
        let mut state = vec![0.0_f32; STATE_SIZE];
        let mut before = vec![0.0_f32; context];
        let mut found = Vec::with_capacity(samples.len().checked_div(window).unwrap_or(0));
        for chunk in samples.chunks(window) {
            let mut input = Vec::with_capacity(context.saturating_add(window));
            input.extend_from_slice(&before);
            input.extend_from_slice(chunk);
            input.resize(context.saturating_add(window), 0.0);
            let split = input.len().saturating_sub(context);
            before = input.get(split..).unwrap_or_default().to_vec();
            let (probability, next) = self.step(input, state, job.sample_rate.0)?;
            state = next;
            found.push(probability);
        }
        Ok(found)
    }

    /// One window through the model: its probability and the next state.
    fn step(
        &mut self,
        input: Vec<f32>,
        state: Vec<f32>,
        sample_rate: u32,
    ) -> Result<(f32, Vec<f32>), JobFailure> {
        let failed = |_| JobFailure::Error;
        let length = input.len();
        let input = Tensor::from_array(([1_usize, length], input)).map_err(failed)?;
        let state = Tensor::from_array(([2_usize, 1, 128], state)).map_err(failed)?;
        let rate = Tensor::from_array(((), vec![i64::from(sample_rate)])).map_err(failed)?;
        let outputs = self
            .session
            .run(ort::inputs!["input" => input, "state" => state, "sr" => rate])
            .map_err(failed)?;
        let probability = outputs
            .get("output")
            .ok_or(JobFailure::Error)?
            .try_extract_tensor::<f32>()
            .map_err(failed)?
            .1
            .first()
            .copied()
            .ok_or(JobFailure::Error)?;
        let next = outputs
            .get("stateN")
            .ok_or(JobFailure::Error)?
            .try_extract_tensor::<f32>()
            .map_err(failed)?
            .1
            .to_vec();
        Ok((probability, next))
    }
}

impl Engine for SileroDetector {
    fn kind(&self) -> &str {
        "silero-onnx"
    }

    fn hears(&self) -> bool {
        false
    }

    fn detects(&self) -> bool {
        true
    }

    fn hear(&mut self, _job: &HearJob) -> Result<(Spoken, Option<Permille>), JobFailure> {
        Err(JobFailure::Refused)
    }

    fn detect(&mut self, job: &DetectJob) -> Result<Vec<SpeechSpan>, JobFailure> {
        let probabilities = self.probabilities(job)?;
        let (window, _) = shape_at(job.sample_rate.0).ok_or(JobFailure::Refused)?;
        let clip = Clip {
            rate: u64::from(job.sample_rate.0),
            window: u64::try_from(window).map_err(|_| JobFailure::Error)?,
            total: u64::try_from(job.pcm.len()).map_err(|_| JobFailure::Error)?,
        };
        Ok(clip.spans(&probabilities))
    }
}

/// A clip's measures, in samples.
struct Clip {
    rate: u64,
    window: u64,
    total: u64,
}

impl Clip {
    /// Samples in `ms` milliseconds.
    fn samples(&self, ms: u64) -> u64 {
        self.rate
            .saturating_mul(ms)
            .checked_div(MS_PER_SECOND)
            .unwrap_or(0)
    }

    /// Stretches of speech from the windows' probabilities, padded and kept inside the clip.
    fn spans(&self, probabilities: &[f32]) -> Vec<SpeechSpan> {
        let mut spans = Vec::new();
        let mut start: Option<u64> = None;
        let mut quiet_since: Option<u64> = None;
        for (at, probability) in (0_u64..).zip(probabilities) {
            let position = at.saturating_mul(self.window);
            if *probability >= THRESHOLD {
                quiet_since = None;
                start = start.or(Some(position));
            } else if *probability < STOP_THRESHOLD {
                let since = *quiet_since.get_or_insert(position);
                let quiet = position.saturating_add(self.window).saturating_sub(since);
                if let Some(begun) = start.filter(|_| quiet >= self.samples(SILENCE_MS)) {
                    self.keep(&mut spans, begun, since);
                    start = None;
                    quiet_since = None;
                }
            }
        }
        if let Some(begun) = start {
            self.keep(&mut spans, begun, self.total);
        }
        spans
    }

    /// Keeps a stretch long enough to be speech, padded.
    fn keep(&self, spans: &mut Vec<SpeechSpan>, start: u64, end: u64) {
        if end.saturating_sub(start) < self.samples(SPEECH_MS_MIN) {
            return;
        }
        let pad = self.samples(PAD_MS);
        spans.push(SpeechSpan {
            start: start.saturating_sub(pad),
            end: end.saturating_add(pad).min(self.total),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_between_silences_is_one_padded_stretch() {
        let clip = Clip {
            rate: 16_000,
            window: 512,
            total: 512 * 40,
        };
        let mut probabilities = vec![0.0_f32; 40];
        for probability in &mut probabilities[10..30] {
            *probability = 0.9;
        }
        let spans = clip.spans(&probabilities);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].start, 512 * 10 - 480);
        assert_eq!(spans[0].end, 512 * 30 + 480);
    }

    #[test]
    fn a_click_is_not_speech() {
        let clip = Clip {
            rate: 16_000,
            window: 512,
            total: 512 * 40,
        };
        let mut probabilities = vec![0.0_f32; 40];
        probabilities[5] = 0.9;
        assert!(clip.spans(&probabilities).is_empty());
    }
}
