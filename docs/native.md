# Native runtimes: how the bridge works

Shruti's own code is Rust. The speech models run on third-party C and C++ runtimes: sherpa-onnx (on ONNX
Runtime), whisper.cpp, ONNX Runtime used directly, and LiteRT (TensorFlow Lite). None of them promises to survive bad input or a
lack of memory: sherpa-onnx ends its process on purpose on many errors, an exception inside ONNX Runtime
can run into the caller, and a crash in C++ takes the whole process with it. A Rust `catch_unwind` helps
with none of this. So the runtimes run in a **worker process** of their own, and the host only ever
sees a typed answer.

Not certified, not a medical device, no claim of compliance with any standard.

## The parts

| Part | Where | What it does |
|---|---|---|
| `Recognise` | `crates/shruti-hear` | The trait: hear one clip in one language with a word list, within a budget; text and an optional confidence, or a typed `HearFailure`. Its contract is on the trait; `shruti_hear::contract::check` proves it for any implementation. |
| `Driver` | `crates/shruti-hear` | Owns a `shruti_core::Dictation`, gives each command the clock's moment, does the wishes with the recognisers named in the settings, the live reader and the placer, and ticks at `Step.next_deadline`. |
| `NativeRecogniser` | `crates/shruti-native` | Implements `Recognise` by sending each clip to a worker process and supervising it. |
| `shruti-native-worker` | `crates/shruti-native/src/bin` | The worker: loads one engine and answers jobs on stdin and stdout. |
| `shruti-fake-worker` | `crates/shruti-native/src/bin` | A worker without a model that crashes, aborts, hangs or answers garbage on purpose, for the supervision tests. |

```
 host process                                   worker process (one engine, one model)
 Driver ─► NativeRecogniser ─ stdin  ─► Hear(id, rate, language, words, PCM16) ─► engine
                 ▲          ◄─ stdout ─ Heard(id, text, confidence) | Failed(id, reason)
                 └ deadline, kill, restart within a budget
```

## The protocol

Length-prefixed binary messages, versioned, little-endian (`crates/shruti-native/src/protocol.rs`):

```
magic "SN" (2) | version (1) | kind (1) | body length u32 (4) | FNV-1a of the body u64 (8) | body
```

| Kind | Direction | Body |
|---|---|---|
| 1 Ready | worker to host | engine kind, hears, detects |
| 2 Hear | host to worker | job id, sample rate, language, word list, PCM16 samples |
| 3 Heard | worker to host | job id, text, confidence in thousandths (65535: none) |
| 4 Detect | host to worker | job id, sample rate, PCM16 samples |
| 5 Speech | worker to host | job id, stretches of speech as sample ranges |
| 6 Failed | worker to host | job id, refused or error |
| 7 Stop | host to worker | nothing |

- Sound travels as PCM16, never as floats; the worker converts at its edge.
- A header is checked (magic, version, kind, length up to 32 MiB) before its body is read, and a body
  grows only as its bytes arrive, so a lying length reserves nothing. A count inside a body is checked
  against the bytes left before anything is reserved. The checksum catches bytes that are not ours.
- `Debug` of every message shows lengths only: no sound, word or heard text reaches a log.
- A new meaning gets a new version; a tag never changes meaning.

## Supervision

`NativeRecogniser::start(command, supervision)` starts the worker at once, so its model loads before the
first clip. Then, for every clip:

1. An empty clip is refused at our edge (`EmptyClip`): some runtimes crash on an empty batch.
2. The job is handed to a writer thread; the answer is awaited from a reader thread until the deadline
   (the request's budget). No wait on the worker can outlast it.
3. One job at a time: `hear` takes `&mut self`, and the worker answers jobs in order.

| What the worker does | Answer | Then |
|---|---|---|
| Answers this job | `Heard` | the worker stays |
| Refuses the job (language, sample rate, kind) | `Refused` | the worker stays |
| Fails on the job | `Error` | the worker stays |
| Exits, crashes or aborts (stream closes) | `Crashed` | killed, collected, a new worker started at once |
| Is given a job the protocol cannot carry (a body over 32 MiB) | `Refused` at once, nothing sent | the worker stays |
| Does not answer by the deadline | `TimedOut` | killed, a new worker started at once, outside the restart budget (a slow part is not a crash) |
| Finds speech past the end of the clip, or out of order | `Broken` | killed, a new worker started at once |
| Answers another job, or bytes that are not a message | `Broken` | killed, a new worker started at once |
| Prints to stdout (a chatty native library) | `Broken` | as above; on Unix the worker sends other stdout writes to its error output, so this does not happen |
| Is not ready within `start_budget` | `TimedOut` while within, then `Unavailable` | killed, a new worker started |
| Cannot be started, or has used up `starts_max` within `start_window` | `Unavailable` | no new start until the window allows |

- A failed job is not retried by the supervisor: the core sends the part to the next recogniser.
- The new worker is started right after the old one is killed, so its model loads while the host goes on;
  the next clip waits for it within its own budget.
- Dropping a `NativeRecogniser` asks the worker to stop, waits `stop_grace`, then kills it and collects
  its exit, so no process or zombie is left.
- `counts()` gives starts, crashes, hangs (of which `timeouts`: jobs that outlasted their budget), broken
  answers, refused starts, and the last start time. Only `timeouts` restarts bypass the restart budget;
  crashes, broken answers and starts that never become ready use it up.

What the worker does to itself before it loads a model (`worker::isolate`), each best effort:

- stdout is kept for the protocol; what anything else writes to stdout goes to the error output (Unix);
- `oom_score_adj` is set to 500, so the kernel ends the worker, not the host, when memory runs out (Linux);
- `--memory-mb N` limits its address space (Unix).

The worker's error output is dropped unless `WorkerCommand::show_errors` is set; the worker itself
writes only what went wrong at start (a missing file, an unknown engine), never sound or text.

### Limits, stated openly

- A recogniser that ignores its budget inside the host process cannot be stopped; only a process can be
  killed. Recognisers that run in the host must keep their own deadline.
- The supervisor's own wait has a small slack beyond the budget (`DEADLINE_SLACK_MS`, 500 ms) for killing
  and collecting a worker.
- On Windows the worker cannot move other stdout writes away; a library that prints there makes the
  stream broken, and the worker is replaced.
- The host must not die of a broken pipe: Rust programs ignore `SIGPIPE` by default. A host written in
  another language that loads the library must do the same.

## The driver

`shruti_hear::Driver` is synchronous and single-threaded: each wish is done inside the call that produced
it, one after another, at most `WISHES_PER_CALL_MAX` per call; the rest waits for the next call. With a
`FakeClock` a test runs the same way every time. A `Wish::Forget` drops a wish still waiting; a wish
whose `until` has passed is not done (the core gives it up by itself on the next tick). Recognisers are
found by the name the settings give them; a name with no recogniser is answered `Unavailable`. Live words
are read by the one `live` recogniser of the `World`.

Because a hearing blocks the call, sound that arrives meanwhile waits in the host. A runner that hears on
threads of its own, one owner per recogniser, is planned as a separate type with the same answers.

## Engines and features

Each runtime is behind a cargo feature of `shruti-native`, so a host builds only what it needs. Without a
feature the worker has no engine and refuses to start (exit code 2).

| Feature | Runtime | `--engine` | Keys |
|---|---|---|---|
| `sherpa` | sherpa-onnx 2.0.4 | `moonshine` | `--tokens`, `--encoder`, and either `--preprocessor` `--uncached-decoder` `--cached-decoder` (v1) or `--merged-decoder` (v2) |
| `sherpa` | | `transducer` | `--tokens --encoder --decoder --joiner` (Zipformer and other transducers) |
| `sherpa` | | `nemo-transducer` | as `transducer` (Parakeet and other NeMo transducers) |
| `sherpa` | | `silero-vad` | `--model` (finds speech; does not hear) |
| `whisper` | whisper.cpp through whisper-rs 0.16.0 | `whisper` | `--model` (ggml file); `--prompt-words yes` sends the word list as the initial prompt |
| `onnx` | ONNX Runtime 1.31 through ort 2.0.0-rc.15 | `silero-onnx` | `--model` (finds speech; does not hear); the library from `ORT_DYLIB_PATH` (set it in `WorkerCommand::environment`) |
| `tflite` | LiteRT 2.5.0 (TensorFlow Lite) through its C API, loaded at run time | `moonshine-tflite` | `--library` (`libLiteRt.so`), `--model` (`moonshine_tiny_5s_i8.tflite`), `--tokenizer` (the model's `tokenizer.json`); 16 kHz only |

Keys for every engine: `--threads N` (default 1), `--languages en,bn` (jobs in other languages are refused
by the engine), `--memory-mb N`. Without `--languages`, an engine whose model hears one language serves only
that one: `moonshine-tflite` and sherpa-onnx `moonshine` serve `en`. `transducer`, `nemo-transducer` and
`whisper` serve every language by default, since the engine cannot tell the model's languages; give an
English-only model (a Zipformer `-en` export, `ggml-tiny.en.bin`) `--languages en`. The sherpa recognisers take `--vad <silero model>`: a 16 kHz clip in which
it finds no speech is answered with empty text without decoding, against text invented in silence.

- Every model file is checked to exist before a runtime sees its path: sherpa-onnx ends the process on a
  missing file.
- The language is forced, never detected. whisper.cpp takes only 16 kHz; sherpa-onnx resamples.
- The sherpa recognisers do not use the word list yet; whisper uses it only when asked (a listed word can
  be written where it was not said).
- No engine gives a confidence yet: the runtimes' raw scores are not calibrated (see `docs/research.md`).
- Do not build `sherpa` and `onnx` into one worker: each brings its own ONNX Runtime. Run two workers.
- `--threads` reaches each runtime: for LiteRT it is the thread count of its CPU (XNNPACK) options; a
  worker started with `--threads 1` runs one thread, with `--threads 4` four (counted in `/proc`).

## Building the native runtimes

| Feature | What the build needs | Rust |
|---|---|---|
| `sherpa` | Nothing local: the `sherpa-onnx-sys` build script downloads a prebuilt static archive from the sherpa-onnx GitHub releases (Linux x64 and arm64, Windows x64, macOS). It checks no checksum; set `SHERPA_ONNX_ARCHIVE_DIR` to a folder with an archive you checked, or `SHERPA_ONNX_LIB_DIR` to built libraries, to avoid the download. | 1.85 |
| `whisper` | CMake, a C and C++ compiler and libclang (for bindgen): `apt-get install cmake clang libclang-dev` on Debian. whisper.cpp is built from the source in the crate. Build with `GGML_NATIVE=ON` in the environment for the CPU's vector instructions: without it the same model decoded about ten times slower on the build machine (1876 against 108 to 185 ms per second of sound). | 1.88 (whisper-rs-sys) |
| `tflite` | Nothing at build time: no TensorFlow, Bazel or C++ compiler. The worker loads LiteRT's C runtime `libLiteRt.so` when it starts, from the path `--library` gives, with `libloading`; the worker checks the file exists first. The library is the one inside Google's official `ai-edge-litert` 2.5.0 wheel for Linux x86-64 (manylinux 2.27, so glibc 2.27 or newer), fetched from PyPI at a pinned URL, checked against the SHA-256 PyPI publishes, and taken out of the wheel by the fetch script; it needs only the C and C++ system libraries. LiteRT's GitHub releases carry prebuilt C libraries for Apple systems only. | 1.88 (libloading 0.9.1) |
| `onnx` | Nothing at build time: ort is built with `load-dynamic`, and the worker loads the ONNX Runtime library (1.31 or newer) when it starts, from `ORT_DYLIB_PATH` (the host sets it in `WorkerCommand::environment`) or the system's library path; the worker checks the file exists first, since ort ends the process when it cannot load it. Use Microsoft's release archive (`onnxruntime-linux-x64-1.31.1.tgz`, fetched and checked by the fetch script). ort's own prebuilt static library was tried and does not link on Debian 12: it needs glibc 2.38. | 1.92 (ort rc.15) |

```sh
cargo build -p shruti-native --release --features sherpa      # worker with sherpa-onnx
cargo build -p shruti-native --release --features tflite      # worker with LiteRT (no native build)
cargo test  -p shruti-native                                  # protocol and supervision, no model
sh crates/shruti-native/scripts/fetch-models.sh /w/target/models
SHRUTI_MODELS=/w/target/models cargo test -p shruti-native --features sherpa \
    --test models -- --ignored --nocapture --test-threads 1
```

The models are third-party and are never committed; `docs/models.md` lists each one with its source,
revision, checksum and licence, and the fetch script checks every checksum before a file is used.

## Measured

On the build machine (Docker `rust:1-bookworm`, 4 CPUs, 5 GB), release build, the test speech of
docs/models.md (6.6 s), 4 threads, 25 Dec 2026. One machine, one clip, five decodings per run, two runs
(both shown; three for LiteRT): an indication, not a benchmark.

| Engine | Worker start to ready | Decoding per second of sound | Next worker ready after `kill -9` |
|---|---|---|---|
| Moonshine tiny int8, sherpa-onnx | 709 to 981 ms | 41 to 65 ms | 723 to 883 ms |
| Whisper tiny.en, whisper.cpp (`GGML_NATIVE=ON`) | 120 to 156 ms | 108 to 185 ms | 161 to 165 ms |
| Moonshine tiny i8, LiteRT 2.5.0 (`moonshine-tflite`) | 121 to 383 ms (383 on the first start, with a cold file cache) | 149 to 247 ms; with `--threads 1` 168 to 190 ms | 138 to 188 ms |
| Silero VAD, sherpa-onnx (comment speech) | 75 to 103 ms | 23 to 27 ms for the whole clip | not measured |
| Silero VAD, ort with ONNX Runtime 1.31.1 | 162 ms | 35 ms for the whole clip | not measured |
| Fake worker, no model | 1 ms | – | 0 to 8 ms (crash, abort, garbage); a hang is cut at its budget |

"Next worker ready" is from the kill to the new worker's ready message: the failed job, the new start and
the model load.

The LiteRT row is slower than sherpa-onnx's Moonshine on the same machine because of the export, not the
runtime: its `decode` signature has no cache and scores the whole 64-token buffer for every new token, as
its model card says; one thread is as fast as four for the same reason (small matrices, one token at a
time). The 6.6 s clip is two windows. On the 16.7 s test clip (four windows) 42 of its 48 words were heard,
and 17 of 18 on the 6.6 s one, when windows were cut at exactly 5 s: a word cut by a window's edge can be
lost, since windows do not overlap. With cuts at quiet frames (below), 44 of 48 and 18 of 18 were heard.

How a long clip is cut (`worker/engines/windows.rs`, whole numbers only): each window ends at the quietest
20 ms frame within the last second before its 5 s boundary (sum of squared samples; on a tie the latest), so
a cut falls in a pause when there is one. A tail window shorter than 0.5 s is dropped when it is near-silent
(mean square below 10,000, about -50 dB of full scale), since the model invents text in a short stretch of
nothing; a louder short tail is heard. A window whose 63 token positions fill up without the end token fails
the job (`Error`): such text never ended and is likely invented, and the core asks the next recogniser.

## Unsafe code

Without the `tflite` feature `shruti-native` forbids `unsafe` (`#![forbid(unsafe_code)]`). The FFI is
inside the bindings (`sherpa-onnx`, `whisper-rs`, `ort`), which offer safe APIs; descriptors and limits are
set through `rustix`'s safe API.

With `tflite`, one file has `unsafe`: `worker/engines/litert.rs`, the edge to LiteRT's C API (deviation
DEV-004). Every block says why it holds. What it relies on:

- the function types and the one struct passed by value (`LiteRtRankedTensorType`, 72 bytes) are copied
  from the LiteRT 2.5.0 C headers, whose static assertions give the sizes; Rust checks the same sizes at
  compile time. Enums cross as plain integers, never as Rust enums;
- the rank is read from a C bit field (`rank : 7`, the lowest bits on Linux x86-64 and arm64); a misread
  rank only makes a shape that the engine refuses at load. The next bit, `has_strides`, must be clear: a
  strided tensor is not dense, and such a model is refused at load;
- a model with more than 64 signatures, or a signature with more than 64 inputs or outputs, is refused at
  load, never read in part;
- the CPU options made for the options list are freed by us if the list does not take them;
- every handle is owned by one `Runtime`, freed in the reverse order of making (buffers, compiled model,
  options, model, environment), and the library is unloaded last;
- a buffer is read or written only between a lock and its unlock, within its size as LiteRT made it.

A fault inside LiteRT still ends the worker process only: the host answers `Crashed` and starts another.

The other exception to the code standard is floating-point arithmetic at the edge where a runtime takes
float samples (`worker/pcm.rs`, deviation DEV-002). The LiteRT engine needs no more float arithmetic:
Moonshine's front end is inside the model, the causal mask is two constants, windows are cut on whole-number
energy, and the next token is chosen by comparing the scores' bits as whole numbers (sign-flipped, so their
order is the order of the values; a NaN never wins), so not even a float comparison is made.

## TensorFlow

Three routes bring a TensorFlow model to Shruti. Only the first is built here.

1. **LiteRT in the worker (`tflite`)**, this engine. LiteRT is the new name of TensorFlow Lite; a `.tflite`
   file runs on its C API (`CompiledModel`), in the supervised worker like every native runtime. The
   engine is written for one model family (Moonshine: raw-sound encoder and a cache-free decoder); another
   `.tflite` speech model needs its own small engine next to it (its signatures, its decoding), and the
   same `litert.rs` edge. The engine checks the signatures' names, types and fixed shapes at load and
   refuses a model that does not fit. Why this way: Google publishes the C runtime prebuilt and checked
   (the PyPI wheel), so nothing of TensorFlow is compiled. The Rust crates `tflitec` and `tflite` were not
   used: both build TensorFlow Lite from source (Bazel or CMake) and wrap the older interpreter API.
2. **Convert to ONNX** for the existing `onnx` and `sherpa` engines: a TensorFlow SavedModel, Keras model
   or `.tflite` file is converted with `tf2onnx` (`python -m tf2onnx.convert --saved-model <dir>
   --output model.onnx --opset 17`, or `--tflite model.tflite`). The result needs its own engine or a
   sherpa-onnx model type, as for any ONNX model; check the converted model's output against the original
   on the test clips before use. Not tried here.
3. **TensorFlow Serving** (or any server): a model served over the network is reached from the host, not
   the worker. Either write a small `shruti_hear::Recognise` adapter for its REST or gRPC API (`POST
   /v1/models/<name>:predict`), and prove it with `shruti_hear::contract::check`, or put it behind an
   OpenAI-style `/v1/audio/transcriptions` front and use the HTTP recogniser (feature `http`) unchanged. Not
   built here.
