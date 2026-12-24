//! sherpa-onnx engines: offline recognisers (Moonshine, Zipformer and other transducers, NeMo
//! transducers such as Parakeet) and Silero VAD. The crate's safe wrapper does the FFI; this file
//! holds no `unsafe`.
//!
//! A recogniser may be given a Silero model with `--vad`: a clip in which it finds no speech is
//! answered with empty text without decoding, against text invented in silence.

use sherpa_onnx::{
    OfflineMoonshineModelConfig, OfflineRecognizer, OfflineRecognizerConfig,
    OfflineTransducerModelConfig, SileroVadModelConfig, VadModelConfig, VoiceActivityDetector,
};
use shruti_core::{Permille, Spoken};

use crate::protocol::{DetectJob, HearJob, JobFailure, SpeechSpan};
use crate::worker::Engine;
use crate::worker::arguments::Arguments;
use crate::worker::engines::{Languages, LoadError, existing_file, optional_file, threads};
use crate::worker::pcm::to_float;

/// The sample rate Silero VAD runs at here.
const VAD_SAMPLE_RATE: i32 = 16_000;

/// Samples Silero looks at in one step at 16 kHz.
const VAD_WINDOW: i32 = 512;

/// Silero's speech threshold: its authors' default.
const VAD_THRESHOLD: f32 = 0.5;

/// Silence, in seconds, that ends a stretch of speech.
const VAD_SILENCE_SECONDS: f32 = 0.25;

/// The shortest stretch of speech, in seconds.
const VAD_SPEECH_SECONDS: f32 = 0.25;

/// The longest stretch before it is split, in seconds: longer than a part can be.
const VAD_SPEECH_SECONDS_MAX: f32 = 60.0;

/// Seconds of sound the detector holds.
const VAD_BUFFER_SECONDS: f32 = 120.0;

/// The most stretches of speech read from one clip.
const SPANS_MAX: usize = 4096;

/// The languages a recogniser of `kind` serves when `--languages` is not given: Moonshine hears
/// English only; a transducer may be any language, so it serves all unless told.
fn languages_default(kind: &str) -> &'static [&'static str] {
    if kind == "moonshine" { &["en"] } else { &[] }
}

/// An offline recogniser of sherpa-onnx.
pub struct SherpaRecogniser {
    kind: String,
    recogniser: OfflineRecognizer,
    detector: Option<SherpaDetector>,
    languages: Languages,
}

impl SherpaRecogniser {
    /// Loads the recogniser of `kind`.
    pub fn load(kind: &str, arguments: &Arguments) -> Result<SherpaRecogniser, LoadError> {
        let mut config = OfflineRecognizerConfig::default();
        config.model_config.tokens = Some(existing_file(arguments, "tokens")?);
        config.model_config.num_threads = threads_i32(arguments)?;
        config.model_config.provider = Some("cpu".to_owned());
        config.decoding_method = Some("greedy_search".to_owned());
        if kind == "moonshine" {
            config.model_config.moonshine = moonshine(arguments)?;
        } else {
            config.model_config.transducer = transducer(arguments)?;
        }
        if kind == "nemo-transducer" {
            config.model_config.model_type = Some("nemo_transducer".to_owned());
        }
        let recogniser =
            OfflineRecognizer::create(&config).ok_or(LoadError::Refused("recogniser"))?;
        let detector = match optional_file(arguments, "vad")? {
            Some(model) => Some(SherpaDetector::with_model(model)?),
            None => None,
        };
        Ok(SherpaRecogniser {
            kind: kind.to_owned(),
            recogniser,
            detector,
            languages: Languages::or(arguments, languages_default(kind)),
        })
    }
}

impl SherpaRecogniser {
    /// True when a speech detector is set and finds no speech in a clip at its rate.
    fn silent(&mut self, rate: i32, samples: &[f32]) -> Result<bool, JobFailure> {
        match &mut self.detector {
            Some(detector) if rate == VAD_SAMPLE_RATE => Ok(detector.spans(samples)?.is_empty()),
            Some(_) | None => Ok(false),
        }
    }
}

impl Engine for SherpaRecogniser {
    fn kind(&self) -> &str {
        &self.kind
    }

    fn hears(&self) -> bool {
        true
    }

    fn detects(&self) -> bool {
        self.detector.is_some()
    }

    fn hear(&mut self, job: &HearJob) -> Result<(Spoken, Option<Permille>), JobFailure> {
        if !self.languages.serves(&job.language) {
            return Err(JobFailure::Refused);
        }
        let rate = i32::try_from(job.sample_rate.0).map_err(|_| JobFailure::Refused)?;
        let samples = to_float(&job.pcm);
        if self.silent(rate, &samples)? {
            return Ok((Spoken::default(), None));
        }
        let stream = self.recogniser.create_stream();
        stream.accept_waveform(rate, &samples);
        self.recogniser.decode(&stream);
        let result = stream.get_result().ok_or(JobFailure::Error)?;
        Ok((Spoken::new(result.text.trim().to_owned()), None))
    }

    fn detect(&mut self, job: &DetectJob) -> Result<Vec<SpeechSpan>, JobFailure> {
        match &mut self.detector {
            Some(detector) => detector.find_speech(job),
            None => Err(JobFailure::Refused),
        }
    }
}

/// Silero VAD in sherpa-onnx.
pub struct SherpaDetector {
    detector: VoiceActivityDetector,
}

impl SherpaDetector {
    /// Loads the model of `--model`.
    pub fn load(arguments: &Arguments) -> Result<SherpaDetector, LoadError> {
        SherpaDetector::with_model(existing_file(arguments, "model")?)
    }

    /// Loads a Silero model file. Every value is set: the wrapper's defaults are all zero.
    fn with_model(model: String) -> Result<SherpaDetector, LoadError> {
        let mut config = VadModelConfig {
            sample_rate: VAD_SAMPLE_RATE,
            num_threads: 1,
            provider: Some("cpu".to_owned()),
            ..VadModelConfig::default()
        };
        config.silero_vad = SileroVadModelConfig {
            model: Some(model),
            threshold: VAD_THRESHOLD,
            min_silence_duration: VAD_SILENCE_SECONDS,
            min_speech_duration: VAD_SPEECH_SECONDS,
            window_size: VAD_WINDOW,
            max_speech_duration: VAD_SPEECH_SECONDS_MAX,
        };
        let detector = VoiceActivityDetector::create(&config, VAD_BUFFER_SECONDS)
            .ok_or(LoadError::Refused("speech detector"))?;
        Ok(SherpaDetector { detector })
    }

    /// The stretches of speech in a clip at 16 kHz.
    fn spans(&mut self, samples: &[f32]) -> Result<Vec<SpeechSpan>, JobFailure> {
        self.detector.reset();
        self.detector.accept_waveform(samples);
        self.detector.flush();
        let mut spans = Vec::new();
        for _ in 0..SPANS_MAX {
            let Some(segment) = self.detector.front() else {
                break;
            };
            let start = u64::try_from(segment.start()).map_err(|_| JobFailure::Error)?;
            let length = u64::try_from(segment.n()).map_err(|_| JobFailure::Error)?;
            let end = start.checked_add(length).ok_or(JobFailure::Error)?;
            spans.push(SpeechSpan { start, end });
            drop(segment);
            self.detector.pop();
        }
        self.detector.clear();
        Ok(spans)
    }
}

impl Engine for SherpaDetector {
    fn kind(&self) -> &str {
        "silero-vad"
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
        self.find_speech(job)
    }
}

impl SherpaDetector {
    /// Finds the speech of a detect job; only 16 kHz is taken.
    fn find_speech(&mut self, job: &DetectJob) -> Result<Vec<SpeechSpan>, JobFailure> {
        if i32::try_from(job.sample_rate.0).ok() != Some(VAD_SAMPLE_RATE) {
            return Err(JobFailure::Refused);
        }
        self.spans(&to_float(&job.pcm))
    }
}

/// The Moonshine files: v1 has a preprocessor and two decoders, v2 one merged decoder.
fn moonshine(arguments: &Arguments) -> Result<OfflineMoonshineModelConfig, LoadError> {
    Ok(OfflineMoonshineModelConfig {
        preprocessor: optional_file(arguments, "preprocessor")?,
        encoder: Some(existing_file(arguments, "encoder")?),
        uncached_decoder: optional_file(arguments, "uncached-decoder")?,
        cached_decoder: optional_file(arguments, "cached-decoder")?,
        merged_decoder: optional_file(arguments, "merged-decoder")?,
    })
}

/// The files of a transducer.
fn transducer(arguments: &Arguments) -> Result<OfflineTransducerModelConfig, LoadError> {
    Ok(OfflineTransducerModelConfig {
        encoder: Some(existing_file(arguments, "encoder")?),
        decoder: Some(existing_file(arguments, "decoder")?),
        joiner: Some(existing_file(arguments, "joiner")?),
    })
}

/// `--threads` as the runtime counts.
fn threads_i32(arguments: &Arguments) -> Result<i32, LoadError> {
    let count = threads(arguments)?;
    i32::try_from(count).map_err(|_| LoadError::Refused("thread count"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-NATIVE-004
    #[test]
    fn moonshine_serves_english_and_a_transducer_every_language_by_default() {
        assert_eq!(languages_default("moonshine"), &["en"]);
        assert!(languages_default("transducer").is_empty());
        assert!(languages_default("nemo-transducer").is_empty());
    }
}
