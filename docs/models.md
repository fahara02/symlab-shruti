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
| Moonshine tiny, English, for LiteRT (`moonshine_tiny_5s_i8.tflite`, 51,936,896 bytes: float32 encoder, int8 decoder; signatures `encode` and `decode`) | Moonshine AI, formerly Useful Sensors (model); Google's `litert-community` (LiteRT export and quantisation) | https://huggingface.co/litert-community/moonshine-tiny/resolve/152d4b5527c532b79cf264a6cf414b7a07978c0b/moonshine_tiny_5s_i8.tflite | Hugging Face commit `152d4b5527c532b79cf264a6cf414b7a07978c0b` | `97abdeea122d579229091659c24c59d988c6419d453a200f6471241a53b9a9b9` | MIT (model card: weights and tokenizer inherited from `UsefulSensors/moonshine-tiny`) | `--engine moonshine-tflite` (feature `tflite`), `--model` |
| Moonshine tiny vocabulary (`tokenizer.json` of the base model, saved as `moonshine-tiny-tokenizer.json`, 1,985,530 bytes, 32,768 tokens, byte-fallback BPE) | Moonshine AI (Hugging Face `moonshine-ai/moonshine-tiny`, formerly `UsefulSensors/moonshine-tiny`) | https://huggingface.co/moonshine-ai/moonshine-tiny/resolve/390624ed33d594443aa4aa221f5b9f283b545b5a/tokenizer.json | Hugging Face commit `390624ed33d594443aa4aa221f5b9f283b545b5a` | `6579793438bc4fbafffacf699169ff53e3769c5a0a0f5e71cdee8853e8130deb` | MIT | `--engine moonshine-tflite`, `--tokenizer` (the LiteRT model card says to take it from the base model) |

## Runtime library fetched for the tests

Not a model, but fetched and checked the same way, for the `onnx` feature (ort loads it at run time):

| Library | Publisher | Source URL | Version | SHA-256 | Licence |
|---|---|---|---|---|---|
| ONNX Runtime for Linux x64 (`onnxruntime-linux-x64-1.31.1.tgz`) | Microsoft | https://github.com/microsoft/onnxruntime/releases/download/v1.31.1/onnxruntime-linux-x64-1.31.1.tgz | 1.31.1 | `c849e36a1ef3e22d4ff217b9d1ce4a3cf5b9467b975610913ae959ad5b16bdc9` | MIT (third-party notices in the archive) |
| LiteRT for Linux x86-64: Google's official Python wheel `ai_edge_litert-2.5.0-cp312-cp312-manylinux_2_27_x86_64.whl`, of which only `ai_edge_litert/libLiteRt.so` (9,180,536 bytes, LiteRT's C runtime) and the licence are taken | Google AI Edge | https://files.pythonhosted.org/packages/68/ea/3a8ed4e44849d5f5b8364073ed32ded4322b35c22bd1242c846860c53ad1/ai_edge_litert-2.5.0-cp312-cp312-manylinux_2_27_x86_64.whl | 2.5.0 (PyPI `ai-edge-litert`) | `6d3ece7af6b2bb80442740f0c7f65da4947501528ff34bce819abe1ac0f8300c` (as PyPI publishes it) | Apache-2.0 (the wheel's `LICENSE`) |

## Test speech

The tests use no recorded voices of their own. They read the speech files shipped inside the Moonshine
archive (`test_wavs/0.wav` and `1.wav`, 16 kHz mono PCM16, and `8k.wav` at 8 kHz, with its words in `test_wavs/trans.txt`), under the archive's
licence. The words are read from that file at run time and are not copied into this repository. The files
appear to come from the LibriSpeech corpus (public-domain audiobook readings, corpus under CC BY 4.0); this
was not confirmed with the archive's publisher.

## Checked before use

- sherpa-onnx loads the Silero file of tag `v6.2` (the real-model tests detect speech with it). Tag `v6.3`
  was not tried.
- The SHA-256 values were taken from the first download on the build machine on 25 Dec 2026; the GitHub
  release and the Hugging Face file publish no checksum of their own, so the values pin what was fetched
  then, not what the publisher signed. Exceptions: the LiteRT `.tflite` file's value is its Hugging Face
  LFS object id, and the LiteRT wheel's is the one PyPI publishes; both matched the download. The
  `tokenizer.json` is not an LFS file; its value was computed from the first download.
- LiteRT 2.5.0 (`libLiteRt.so` from the wheel above) loads `moonshine_tiny_5s_i8.tflite` on the CPU (XNNPACK)
  and the real-model tests hear with it. The float32 file and the chip-specific NPU files of the same
  repository were not tried. The C functions the engine calls were checked to be exported by that
  library (`nm -D`); a later LiteRT may change them.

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

## The sherpa-onnx library linked at build time

With the `sherpa` feature, the build script of `sherpa-onnx-sys` 2.0.4 links sherpa-onnx's prebuilt static
library (Apache-2.0). Left alone, it downloads the archive from the project's GitHub release **without checking a
checksum**. `crates/shruti-native/scripts/fetch-models.sh` fetches the archive for this machine, checks it against
the SHA-256 GitHub publishes for the release asset, and prints the `SHERPA_ONNX_ARCHIVE_DIR` to build with, so
nothing unchecked is downloaded at build time.

| Archive | URL | SHA-256 | Size |
|---|---|---|---|
| `sherpa-onnx-v2.0.4-linux-x64-static-lib.tar.bz2` | `https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.4/` + name | `26b2dcc7d07885bf3d0662c656bd6f8bdd24f83dad024fead68b1571aba052ed` | 25,417,761 |
| `sherpa-onnx-v2.0.4-linux-aarch64-static-lib.tar.bz2` | same release | `c0bf26fb6bee71201992fed8b331d5788041f95c5a38697f10d4926787502916` | 23,947,180 |

The x86-64 checksum was also confirmed on a copy downloaded by the build. Other platforms: download the archive named
in `sherpa-onnx-sys`'s build script and check it against the release's published digest before setting
`SHERPA_ONNX_ARCHIVE_DIR`.
