//! whisper.cpp through whisper-rs. The language is forced, never detected; the word list is
//! given as the initial prompt only when `--prompt-words yes`, because a listed word can be
//! written where it was not said. The crate's safe API does the FFI; this file holds no
//! `unsafe`.

use shruti_core::{Permille, Spoken};
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
};

use crate::protocol::{DetectJob, HearJob, JobFailure, SpeechSpan};
use crate::worker::Engine;
use crate::worker::arguments::Arguments;
use crate::worker::engines::{Languages, LoadError, existing_file, threads};
use crate::worker::pcm::to_float;

/// The only sample rate whisper.cpp takes.
const WHISPER_SAMPLE_RATE: u32 = 16_000;

/// Candidates of greedy decoding: one, so the same clip gives the same text.
const BEST_OF: i32 = 1;

/// The longest prompt made of the word list, in bytes: whisper keeps the end of a long prompt
/// only, so a longer one would lose words anyway.
const PROMPT_BYTES_MAX: usize = 800;

/// whisper.cpp with one model and one state, reused for every clip.
pub struct WhisperRecogniser {
    state: WhisperState,
    threads: i32,
    prompt_words: bool,
    languages: Languages,
}

impl WhisperRecogniser {
    /// Loads the ggml model of `--model`.
    pub fn load(arguments: &Arguments) -> Result<WhisperRecogniser, LoadError> {
        whisper_rs::install_logging_hooks();
        let model = existing_file(arguments, "model")?;
        let context = WhisperContext::new_with_params(&model, WhisperContextParameters::default())
            .map_err(|_| LoadError::Refused("whisper model"))?;
        let state = context
            .create_state()
            .map_err(|_| LoadError::Refused("whisper state"))?;
        let count = threads(arguments)?;
        Ok(WhisperRecogniser {
            state,
            threads: i32::try_from(count).map_err(|_| LoadError::Refused("thread count"))?,
            prompt_words: arguments.get("prompt-words") == Some("yes"),
            languages: Languages::of(arguments),
        })
    }

    /// The decoding settings for one job.
    fn params<'a>(&self, language: &'a str, prompt: &'a str) -> FullParams<'a, 'a> {
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: BEST_OF });
        params.set_n_threads(self.threads);
        params.set_language(Some(language));
        params.set_detect_language(false);
        params.set_translate(false);
        params.set_no_context(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        if !prompt.is_empty() {
            params.set_initial_prompt(prompt);
        }
        params
    }
}

impl Engine for WhisperRecogniser {
    fn kind(&self) -> &str {
        "whisper"
    }

    fn hears(&self) -> bool {
        true
    }

    fn detects(&self) -> bool {
        false
    }

    fn hear(&mut self, job: &HearJob) -> Result<(Spoken, Option<Permille>), JobFailure> {
        if !self.languages.serves(&job.language) || job.sample_rate.0 != WHISPER_SAMPLE_RATE {
            return Err(JobFailure::Refused);
        }
        let prompt = if self.prompt_words {
            prompt_of(&job.words)
        } else {
            String::new()
        };
        let params = self.params(&job.language, &prompt);
        let samples = to_float(&job.pcm);
        self.state
            .full(params, &samples)
            .map_err(|_| JobFailure::Error)?;
        let mut text = String::new();
        for segment in self.state.as_iter() {
            let piece = segment.to_str().map_err(|_| JobFailure::Error)?;
            text.push_str(piece);
        }
        Ok((Spoken::new(text.trim().to_owned()), None))
    }

    fn detect(&mut self, _job: &DetectJob) -> Result<Vec<SpeechSpan>, JobFailure> {
        Err(JobFailure::Refused)
    }
}

/// The word list as a prompt: the words that fit within [`PROMPT_BYTES_MAX`]; a word with a NUL
/// byte is left out, as the runtime cannot take it.
fn prompt_of(words: &[String]) -> String {
    let mut prompt = String::new();
    for word in words.iter().filter(|word| !word.contains('\0')) {
        let needed = prompt.len().saturating_add(word.len()).saturating_add(2);
        if needed > PROMPT_BYTES_MAX {
            break;
        }
        if !prompt.is_empty() {
            prompt.push_str(", ");
        }
        prompt.push_str(word);
    }
    prompt
}
