//! Moonshine on LiteRT (TensorFlow Lite): the `.tflite` export of `litert-community`, with two
//! signatures. `encode` takes 5 s of raw 16 kHz sound (its front end is inside the graph, so no
//! features are computed here) and gives the encoder's states; `decode` takes the states, the
//! tokens so far and a causal mask, and gives the next token's scores at every position. Decoding
//! is greedy, from the start token until the end token, as the model card says; a window whose
//! 64 token positions fill up without the end token is a failed job, not text. A clip longer than
//! one window is heard window after window, each sample once, cut at quiet frames (`windows.rs`).
//! The text is made from the model's own vocabulary (`--tokenizer`). The model hears English
//! only, so the engine serves `en` unless `--languages` says otherwise. The calls into LiteRT are
//! in `litert.rs`; this file holds no `unsafe`, and no float arithmetic: the next token is chosen
//! by comparing the scores' bits as whole numbers.

use shruti_core::{Permille, Spoken};

use crate::protocol::{DetectJob, HearJob, JobFailure, SpeechSpan};
use crate::worker::Engine;
use crate::worker::arguments::Arguments;
use crate::worker::engines::litert::{ELEMENT_FLOAT32, ELEMENT_INT32, Place, Runtime, Signature};
use crate::worker::engines::vocabulary::Vocabulary;
use crate::worker::engines::windows::windows;
use crate::worker::engines::{Languages, LoadError, existing_file, threads};
use crate::worker::pcm::to_float;

/// The only sample rate the model takes.
const SAMPLE_RATE: u32 = 16_000;

/// Samples in one window: 5 s at 16 kHz.
const WINDOW_SAMPLES: usize = 80_000;

/// Token positions in one window.
const TOKENS_MAX: usize = 64;

/// The token that starts the text.
const START_TOKEN: i32 = 1;

/// The token that ends it.
const END_TOKEN: i32 = 2;

/// The languages served when `--languages` is not given: the model hears English only.
const LANGUAGES_DEFAULT: &[&str] = &["en"];

/// The mask's value above the diagonal, as the model card's reference code has it: a position
/// never looks at a later one.
const MASKED: f32 = -1.0e9;

/// The mask's value on and below the diagonal.
const SEEN: f32 = 0.0;

/// Where the decoder's three inputs and its scores are.
#[derive(Clone, Copy, Debug)]
struct Decoder {
    states: Place,
    tokens: Place,
    mask: Place,
    scores: Place,
    /// Tokens in the vocabulary: the last dimension of the scores.
    vocabulary_size: usize,
}

/// Moonshine tiny on LiteRT.
pub struct MoonshineTflite {
    runtime: Runtime,
    encode: usize,
    decoder: Decoder,
    vocabulary: Vocabulary,
    languages: Languages,
}

impl MoonshineTflite {
    /// Loads `--library` (LiteRT), `--model` (the `.tflite` file) and `--tokenizer`.
    pub fn load(arguments: &Arguments) -> Result<MoonshineTflite, LoadError> {
        let library = existing_file(arguments, "library")?;
        let model = existing_file(arguments, "model")?;
        let tokenizer = existing_file(arguments, "tokenizer")?;
        let vocabulary = Vocabulary::load(&tokenizer)?;
        let mut runtime = Runtime::load(&library, &model, threads(arguments)?)?;
        let encode = encoder(runtime.signatures())?;
        let decoder = decoder(runtime.signatures(), encode)?;
        runtime
            .write(decoder.mask, &causal_mask())
            .map_err(|_| LoadError::Refused("decoder mask"))?;
        Ok(MoonshineTflite {
            runtime,
            encode,
            decoder,
            vocabulary,
            languages: Languages::or(arguments, LANGUAGES_DEFAULT),
        })
    }

    /// The tokens heard in one window of up to 5 s; an error when the window's token positions
    /// fill up before the end token.
    fn window(&mut self, samples: &[f32], heard: &mut Vec<usize>) -> Result<(), JobFailure> {
        let input = Place {
            signature: self.encode,
            input: true,
            index: 0,
        };
        let output = Place {
            signature: self.encode,
            input: false,
            index: 0,
        };
        self.runtime.write(input, &window_bytes(samples))?;
        self.runtime.run(self.encode)?;
        let states = self.runtime.read(output, <[u8]>::to_vec)?;
        let decoder = self.decoder;
        self.runtime.write(decoder.states, &states)?;
        let runtime = &mut self.runtime;
        decode_greedy(heard, |tokens, row| {
            runtime.write(decoder.tokens, &tokens_bytes(tokens))?;
            runtime.run(decoder.scores.signature)?;
            runtime
                .read(decoder.scores, |scores| {
                    best(scores, row, decoder.vocabulary_size)
                })?
                .ok_or(JobFailure::Error)
        })
    }
}

/// Greedy decoding of one window: `next` gives the best token after the tokens so far, read at
/// a row of the scores. Ends at the end token; when the token positions fill up first, the
/// window is a failed job ([`JobFailure::Error`]), so the host tries the next recogniser
/// rather than taking text that never ended.
fn decode_greedy(
    heard: &mut Vec<usize>,
    mut next: impl FnMut(&[i32; TOKENS_MAX], usize) -> Result<usize, JobFailure>,
) -> Result<(), JobFailure> {
    let mut tokens = [END_TOKEN; TOKENS_MAX];
    tokens[0] = START_TOKEN;
    for position in 1..TOKENS_MAX {
        let found = next(&tokens, position.saturating_sub(1))?;
        let token = i32::try_from(found).map_err(|_| JobFailure::Error)?;
        if token == END_TOKEN {
            return Ok(());
        }
        *tokens.get_mut(position).ok_or(JobFailure::Error)? = token;
        heard.push(found);
    }
    Err(JobFailure::Error)
}

impl Engine for MoonshineTflite {
    fn kind(&self) -> &str {
        "moonshine-tflite"
    }

    fn hears(&self) -> bool {
        true
    }

    fn detects(&self) -> bool {
        false
    }

    fn hear(&mut self, job: &HearJob) -> Result<(Spoken, Option<Permille>), JobFailure> {
        if !admits(&self.languages, job) {
            return Err(JobFailure::Refused);
        }
        let mut heard = Vec::new();
        for window in windows(&job.pcm, WINDOW_SAMPLES) {
            let samples = to_float(job.pcm.get(window).ok_or(JobFailure::Error)?);
            self.window(&samples, &mut heard)?;
        }
        let text = self.vocabulary.text(&heard)?;
        Ok((Spoken::new(text.trim().to_owned()), None))
    }

    fn detect(&mut self, _job: &DetectJob) -> Result<Vec<SpeechSpan>, JobFailure> {
        Err(JobFailure::Refused)
    }
}

/// True when the engine takes the job: sound in it, at 16 kHz, in a language it serves. Checked
/// before anything reaches the runtime.
fn admits(languages: &Languages, job: &HearJob) -> bool {
    !job.pcm.is_empty() && job.sample_rate.0 == SAMPLE_RATE && languages.serves(&job.language)
}

/// The `encode` signature: one input of 5 s of 32-bit floats, one 32-bit float output.
fn encoder(signatures: &[Signature]) -> Result<usize, LoadError> {
    let index = signatures
        .iter()
        .position(|signature| signature.key == "encode")
        .ok_or(LoadError::Refused("encode signature"))?;
    let signature = signatures
        .get(index)
        .ok_or(LoadError::Refused("encode signature"))?;
    let fits = match (signature.inputs.as_slice(), signature.outputs.as_slice()) {
        ([sound], [states]) => {
            sound.element_type == ELEMENT_FLOAT32
                && sound.shape == [1, WINDOW_SAMPLES]
                && states.element_type == ELEMENT_FLOAT32
        }
        _ => false,
    };
    if fits {
        Ok(index)
    } else {
        Err(LoadError::Refused("encode signature"))
    }
}

/// The `decode` signature: its inputs found by type and shape (states as `encode` gives them,
/// tokens, mask), and its scores `[1, 64, vocabulary]`.
fn decoder(signatures: &[Signature], encode: usize) -> Result<Decoder, LoadError> {
    let refused = LoadError::Refused("decode signature");
    let states_shape = signatures
        .get(encode)
        .and_then(|signature| signature.outputs.first())
        .map(|tensor| tensor.shape.clone())
        .ok_or(refused.clone())?;
    let signature = signatures
        .iter()
        .position(|signature| signature.key == "decode")
        .ok_or(refused.clone())?;
    let found = signatures.get(signature).ok_or(refused.clone())?;
    let input = |element_type: i32, shape: &[usize]| {
        found
            .inputs
            .iter()
            .position(|tensor| tensor.element_type == element_type && tensor.shape == shape)
            .map(|index| Place {
                signature,
                input: true,
                index,
            })
    };
    let vocabulary_size = vocabulary_size(found).ok_or(refused.clone())?;
    Ok(Decoder {
        states: input(ELEMENT_FLOAT32, &states_shape).ok_or(refused.clone())?,
        tokens: input(ELEMENT_INT32, &[1, TOKENS_MAX]).ok_or(refused.clone())?,
        mask: input(ELEMENT_FLOAT32, &[1, 1, TOKENS_MAX, TOKENS_MAX]).ok_or(refused)?,
        scores: Place {
            signature,
            input: false,
            index: 0,
        },
        vocabulary_size,
    })
}

/// The vocabulary's size, from the decoder's one output of scores `[1, 64, vocabulary]`.
fn vocabulary_size(decode: &Signature) -> Option<usize> {
    match decode.outputs.as_slice() {
        [scores] if scores.element_type == ELEMENT_FLOAT32 => match scores.shape.as_slice() {
            [1, TOKENS_MAX, size] if *size > 0 => Some(*size),
            _ => None,
        },
        _ => None,
    }
}

/// The causal mask `[1, 1, 64, 64]` as bytes: [`SEEN`] on and below the diagonal, [`MASKED`]
/// above it.
fn causal_mask() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(TOKENS_MAX.saturating_mul(TOKENS_MAX).saturating_mul(4));
    for row in 0..TOKENS_MAX {
        for column in 0..TOKENS_MAX {
            let value = if column <= row { SEEN } else { MASKED };
            bytes.extend_from_slice(&value.to_ne_bytes());
        }
    }
    bytes
}

/// One window of samples as the bytes of `[1, 80000]` floats, zero after the sound.
fn window_bytes(samples: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(WINDOW_SAMPLES.saturating_mul(4));
    for sample in samples.iter().take(WINDOW_SAMPLES) {
        bytes.extend_from_slice(&sample.to_ne_bytes());
    }
    bytes.resize(WINDOW_SAMPLES.saturating_mul(4), 0);
    bytes
}

/// The tokens as the bytes of `[1, 64]` 32-bit integers.
fn tokens_bytes(tokens: &[i32; TOKENS_MAX]) -> Vec<u8> {
    tokens
        .iter()
        .flat_map(|token| token.to_ne_bytes())
        .collect()
}

/// The token with the highest score in one row of the scores; the first one on a tie, and a
/// score that is not a number never wins. The 32-bit float scores are compared through their
/// bits as whole numbers ([`ordered`]), with no float arithmetic and no float comparison.
fn best(scores: &[u8], row: usize, vocabulary_size: usize) -> Option<usize> {
    let row_bytes = vocabulary_size.checked_mul(4)?;
    let start = row.checked_mul(row_bytes)?;
    let bytes = scores.get(start..start.checked_add(row_bytes)?)?;
    let mut found: Option<(usize, u32)> = None;
    for (token, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let Some(score) = ordered(u32::from_ne_bytes(*chunk)) else {
            continue;
        };
        if found.is_none_or(|(_, highest)| score > highest) {
            found = Some((token, score));
        }
    }
    found.map(|(token, _)| token)
}

/// The bits of an IEEE 754 single as a whole number in the order of the values (negative
/// numbers below positive ones, both zeros next to each other); `None` for a NaN.
const fn ordered(bits: u32) -> Option<u32> {
    const SIGN: u32 = 0x8000_0000;
    const INFINITY: u32 = 0x7F80_0000;
    if bits & !SIGN > INFINITY {
        None
    } else if bits & SIGN == 0 {
        Some(bits | SIGN)
    } else {
        Some(!bits)
    }
}

#[cfg(test)]
mod tests {
    use shruti_core::SampleRate;

    use super::*;

    fn scores(rows: &[&[f32]]) -> Vec<u8> {
        rows.iter()
            .flat_map(|row| row.iter())
            .flat_map(|score| score.to_ne_bytes())
            .collect()
    }

    #[test]
    fn the_best_token_is_read_from_its_row() {
        let found = scores(&[&[0.1, 0.9, 0.2], &[3.0, f32::NAN, 3.0]]);
        assert_eq!(best(&found, 0, 3), Some(1));
        assert_eq!(best(&found, 1, 3), Some(0));
        assert_eq!(best(&found, 2, 3), None);
        assert_eq!(best(&scores(&[&[f32::NAN, f32::NAN]]), 0, 2), None);
    }

    // covers: REQ-TFLITE-005
    #[test]
    fn a_window_that_never_ends_is_a_failed_job() {
        let mut heard = Vec::new();
        let endless = decode_greedy(&mut heard, |_, _| Ok(7));
        assert_eq!(endless, Err(JobFailure::Error));
        assert_eq!(heard.len(), TOKENS_MAX - 1);
        let mut heard = Vec::new();
        let ends = decode_greedy(&mut heard, |tokens, row| {
            assert_eq!(tokens[0], START_TOKEN);
            Ok(if row < 3 { 9 } else { 2 })
        });
        assert_eq!((ends, heard), (Ok(()), vec![9, 9, 9]));
    }

    // covers: REQ-TFLITE-007
    #[test]
    fn scores_are_ordered_through_their_bits() {
        let values = [
            f32::NEG_INFINITY,
            -2.5,
            -1.0e-30,
            0.0,
            1.0e-30,
            0.75,
            3.0,
            f32::INFINITY,
        ];
        let keys: Vec<u32> = values
            .iter()
            .map(|value| ordered(value.to_bits()).unwrap())
            .collect();
        assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(ordered(f32::NAN.to_bits()), None);
        assert_eq!(ordered((-f32::NAN).to_bits()), None);
        assert_eq!(best(&scores(&[&[-3.0, -1.0, -2.0]]), 0, 3), Some(1));
    }

    #[test]
    fn the_mask_hides_later_positions_only() {
        let mask = causal_mask();
        let at = |row: usize, column: usize| {
            let start = (row * TOKENS_MAX + column) * 4;
            f32::from_ne_bytes(mask[start..start + 4].try_into().unwrap())
        };
        assert_eq!(mask.len(), TOKENS_MAX * TOKENS_MAX * 4);
        assert_eq!(at(0, 0), SEEN);
        assert_eq!(at(0, 1), MASKED);
        assert_eq!(at(63, 62), SEEN);
        assert_eq!(at(5, 63), MASKED);
    }

    #[test]
    fn a_short_window_is_padded_with_silence() {
        let bytes = window_bytes(&[0.5, -0.5]);
        assert_eq!(bytes.len(), WINDOW_SAMPLES * 4);
        assert_eq!(&bytes[..4], &0.5_f32.to_ne_bytes());
        assert!(bytes[8..].iter().all(|byte| *byte == 0));
    }

    fn moonshine_signatures(tokens_shape: &[usize]) -> Vec<Signature> {
        use crate::worker::engines::litert::Tensor;
        let encode = Signature {
            key: "encode".to_owned(),
            inputs: vec![Tensor::without_buffer(
                ELEMENT_FLOAT32,
                &[1, WINDOW_SAMPLES],
            )],
            outputs: vec![Tensor::without_buffer(ELEMENT_FLOAT32, &[1, 207, 288])],
        };
        let decode = Signature {
            key: "decode".to_owned(),
            inputs: vec![
                Tensor::without_buffer(ELEMENT_FLOAT32, &[1, 1, 64, 64]),
                Tensor::without_buffer(ELEMENT_INT32, tokens_shape),
                Tensor::without_buffer(ELEMENT_FLOAT32, &[1, 207, 288]),
            ],
            outputs: vec![Tensor::without_buffer(ELEMENT_FLOAT32, &[1, 64, 32_768])],
        };
        vec![decode, encode]
    }

    // covers: REQ-TFLITE-001
    #[test]
    fn the_signatures_are_found_by_name_and_inputs_by_type_and_shape() {
        let signatures = moonshine_signatures(&[1, 64]);
        let encode = encoder(&signatures).unwrap();
        assert_eq!(encode, 1);
        let found = decoder(&signatures, encode).unwrap();
        assert_eq!(
            (found.mask.index, found.tokens.index, found.states.index),
            (0, 1, 2)
        );
        assert_eq!(found.vocabulary_size, 32_768);
        assert!(found.scores.signature == 0 && !found.scores.input);
    }

    // covers: REQ-TFLITE-001
    #[test]
    fn a_model_without_the_needed_signatures_is_refused() {
        let signatures = moonshine_signatures(&[1, 32]);
        let refused = LoadError::Refused("decode signature");
        assert_eq!(decoder(&signatures, 1).map(|_| ()), Err(refused));
        let mut renamed = moonshine_signatures(&[1, 64]);
        renamed[1].key = "run".to_owned();
        let refused = LoadError::Refused("encode signature");
        assert_eq!(encoder(&renamed), Err(refused));
    }

    // covers: REQ-TFLITE-002
    #[test]
    fn empty_clips_other_rates_and_other_languages_are_refused_before_the_runtime() {
        let job = |pcm: Vec<i16>, rate: u32, language: &str| HearJob {
            id: 1,
            sample_rate: SampleRate(rate),
            language: language.to_owned(),
            words: Vec::new(),
            pcm,
        };
        let english = Languages(vec!["en".to_owned()]);
        assert!(admits(&english, &job(vec![1; 160], 16_000, "en")));
        assert!(!admits(&english, &job(Vec::new(), 16_000, "en")));
        assert!(!admits(&english, &job(vec![1; 80], 8_000, "en")));
        assert!(!admits(&english, &job(vec![1; 160], 16_000, "bn")));
    }
}
