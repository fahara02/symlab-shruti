# Models

The models Shruti's tests and examples load. Every one is third-party: it is fetched from its publisher at
a pinned URL, its SHA-256 is checked before any code loads it (`crates/shruti-native/scripts/fetch-models.sh`),
and it is never committed to this repository. A model is added here before code loads it.

Not certified, not a medical device, no claim of compliance with any standard. The tests show that the
bridge to these models works; they say nothing about how well a model hears a given speaker or language.

| Model | Publisher | Source URL | Revision | SHA-256 | Licence | Used by |
|---|---|---|---|---|---|---|
| Moonshine tiny, English, int8, for sherpa-onnx (`sherpa-onnx-moonshine-tiny-en-int8.tar.bz2`, 107.6 MB) | Useful Sensors (model); k2-fsa (ONNX export and archive) | https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-moonshine-tiny-en-int8.tar.bz2 | sherpa-onnx release tag `asr-models`, archive dated 26 Oct 2024 | `d5fe6ec4334fef36255b2a4010412cad4c007e33103fec62fb5d17cad88086f2` | MIT (the archive's `LICENSE`, Copyright 2024 Useful Sensors) | `--engine moonshine` (feature `sherpa`) |
| Silero VAD (`silero_vad.onnx`, 2.3 MB) | Silero Team (snakers4) | https://github.com/snakers4/silero-vad/raw/v6.2/src/silero_vad/data/silero_vad.onnx | tag `v6.2` | `1a153a22f4509e292a94e67d6f9b85e8deb25b4988682b7e174c65279d8788e3` | MIT | `--engine silero-vad` (feature `sherpa`), `--engine silero-onnx` (feature `onnx`), `--vad` |
| Whisper tiny.en, ggml (`ggml-tiny.en.bin`, 77.7 MB) | OpenAI (model); ggerganov / whisper.cpp (ggml conversion) | https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-tiny.en.bin | Hugging Face commit `5359861c739e955e79d9a303bcbc70fb988958b1` | `921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f` | MIT | `--engine whisper` (feature `whisper`) |

## Runtime library fetched for the tests

Not a model, but fetched and checked the same way, for the `onnx` feature (ort loads it at run time):

| Library | Publisher | Source URL | Version | SHA-256 | Licence |
|---|---|---|---|---|---|
| ONNX Runtime for Linux x64 (`onnxruntime-linux-x64-1.31.1.tgz`) | Microsoft | https://github.com/microsoft/onnxruntime/releases/download/v1.31.1/onnxruntime-linux-x64-1.31.1.tgz | 1.31.1 | `c849e36a1ef3e22d4ff217b9d1ce4a3cf5b9467b975610913ae959ad5b16bdc9` | MIT (third-party notices in the archive) |

## Test speech

The tests use no recorded voices of their own. They read the speech files shipped inside the Moonshine
archive (`test_wavs/0.wav`, 16 kHz mono PCM16, with its words in `test_wavs/trans.txt`), under the archive's
licence. The words are read from that file at run time and are not copied into this repository. The files
appear to come from the LibriSpeech corpus (public-domain audiobook readings, corpus under CC BY 4.0); this
was not confirmed with the archive's publisher.

## Checked before use

- sherpa-onnx loads the Silero file of tag `v6.2` (the real-model tests detect speech with it). Tag `v6.3`
  was not tried.
- The SHA-256 values were taken from the first download on the build machine on 25 Dec 2026; the GitHub
  release and the Hugging Face file publish no checksum of their own, so the values pin what was fetched
  then, not what the publisher signed.

## The lab page (`site/`)

The demo page runs a speech model in the browser on sherpa-onnx's WebAssembly build. The page fetches every file
below from its publisher at run time, checks its SHA-256 before use (`site/src/hearing/fetch-pinned.js`), and keeps
the checked bytes in the browser's cache storage. The list in code is `site/src/hearing/sources.js`; it must match
these tables. Nothing here is copied into the site or the repository. The SHA-256 of a Hugging Face LFS file is the
file's own object id as Hugging Face publishes it; the others were computed from the first download on 25 Dec 2026.
The URL of each file is `<repository>/resolve/<revision>/<path>`.

### Runtime

sherpa-onnx (Apache-2.0), the WebAssembly build of its speech-detection-and-recognition demo as k2-fsa publishes it
in the Hugging Face space `https://huggingface.co/spaces/k2-fsa/web-assembly-vad-asr-sherpa-onnx-zh-zipformer-ctc`,
revision `9d5fc71d88ab1222ed1af2274fb194592af48455`. The build carries a data package with another model; the page
never fetches it (it answers the runtime's request for the package with an empty one) and writes its own model files
into the runtime's memory file system instead.

| Path | Size | SHA-256 | Licence |
|---|---|---|---|
| `sherpa-onnx-wasm-main-vad-asr.js` | 95,308 | `8a7f50a3e4e5930749e8aff9ad98f03753b87490e7796c576947611439dae9d0` | Apache-2.0 |
| `sherpa-onnx-wasm-main-vad-asr.wasm` | 11,722,172 | `e4dead1d159c531282e635069fa9e028175dee71f3f90908186994655425b3ce` | Apache-2.0 |
| `sherpa-onnx-asr.js` | 47,391 | `6297ed7520e0b4569486cd89be89045146728605418254fec4172194abc36c8d` | Apache-2.0 |

### Models

| Model | Publisher | Repository | Revision | Licence | Used as |
|---|---|---|---|---|---|
| Zipformer small, English (LibriSpeech), int8, offline transducer | k2-fsa (icefall model, sherpa-onnx export) | `https://huggingface.co/csukuangfj/sherpa-onnx-zipformer-small-en-2023-06-26` | `e8add5377a6cb7b629b5a0e08d6afe7a73442814` | Apache-2.0 | first recogniser (greedy search), live words, and the optional second hearing by beam search |
| Moonshine tiny, English, int8 | Useful Sensors (model); k2-fsa (sherpa-onnx export) | `https://huggingface.co/csukuangfj/sherpa-onnx-moonshine-tiny-en-int8` | `bf2b762c076d8ea61e2af0b3851c9564fb77552e` | MIT | optional second hearing |

| File | Size | SHA-256 |
|---|---|---|
| Zipformer `encoder-epoch-99-avg-1.int8.onnx` | 26,015,366 | `3a6ac78a31cc2c60ca8c1e2e2f43c878fbbcaf051ada4900e0a42ef8ba53d375` |
| Zipformer `decoder-epoch-99-avg-1.int8.onnx` | 1,307,236 | `f462ab9189ba6f9b2658774e6bf3d651913de54a3833655dc5e093e2f5e4c2b6` |
| Zipformer `joiner-epoch-99-avg-1.int8.onnx` | 259,335 | `6b183b6ec656e4d3ca6b86d0aeca992dac14df80aae6b416d7c068d0ff2bd4d7` |
| Zipformer `tokens.txt` | 5,048 | `49e3c2646595fd907228b3c6787069658f67b17377c60aeb8619c4551b2316fb` |
| Moonshine `preprocess.onnx` | 6,800,738 | `f33addce61a143460fe753b5ee5b7db255e5140b5b779c065b94f6c83ff0bf4e` |
| Moonshine `encode.int8.onnx` | 18,249,187 | `8774dfba578de027ec6595c2c654a0836434489bc963a0db124a7f181f571acb` |
| Moonshine `uncached_decode.int8.onnx` | 53,216,096 | `216737000dd5881a17aa043f6bbd286add33e4c3b0ae257153e2ec15438bdc41` |
| Moonshine `cached_decode.int8.onnx` | 45,264,830 | `2aff28bba6a03d8dcf5c9feac45462629bae37317442299f28115ad09da773f6` |
| Moonshine `tokens.txt` | 436,688 | `1165c2aeb9f72f457a83be2d459a09054f27490acd9b41bd43794dfd25e296ea` |

### Prepared clips

The page without a microphone plays these recordings through the capture path a microphone takes, and the browser
tests use them. They are test recordings that sherpa-onnx ships with its models, LibriSpeech readings (CC BY 4.0).
Only the recording is fetched from the Parakeet repository, not its model.

| Clip | Repository, revision, path | Size | SHA-256 | Licence |
|---|---|---|---|---|
| “well, I don't wish to see it any more …” | `https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8`, `c71fb9dd741f3f98f5149db796c59affd29341f3`, `test_wavs/0.wav` | 237,964 | `5fceacff0315d49cb59fcc505bcecf1ed5f2f35c2897b1e65a59f30e5d922150` | CC BY 4.0 |
| “yet these thoughts affected …” (LibriSpeech 1221-135766-0002, 8 kHz) | the Zipformer repository above, `test_wavs/8k.wav` | 77,244 | `f6f3c8b33e2534cdc154fe773ad2750f1f6a2ca5096179cdf037ae782456613e` | CC BY 4.0 |
