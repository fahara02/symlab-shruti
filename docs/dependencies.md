# What Shruti is built on

Every outside crate Shruti uses, why, and under which licence. Versions are pinned exactly (`=x.y.z`), so a build
today and a build next year use the same code. Each `Cargo.toml` repeats the reason beside the line.

The heart has none: `shruti-core` and `shruti-place` depend on nothing but the standard library. Everything below
is at the edges, and most of it only behind a cargo feature you turn on.

## By crate

| Crate | Depends on | Licence | Why | Only with |
|---|---|---|---|---|
| `shruti-core` | nothing | | A pure state machine needs no help. | |
| `shruti-place` | nothing | | Rules over words. | |
| `shruti-hear` | `ureq =3.6.0` | MIT OR Apache-2.0 | A small blocking HTTP client with per-request timeouts and bounded reads. | `http` |
| | `rustls =0.23.49` (ring) | Apache-2.0 OR ISC OR MIT | TLS without OpenSSL. | `http` |
| | `serde_json =1.0.157` | MIT OR Apache-2.0 | Reading a transcription service's answer. | `http` |
| `shruti-native` | `sherpa-onnx =2.0.4` | Apache-2.0 | Zipformer, Moonshine, Parakeet and other ONNX speech models. | `sherpa` |
| | `whisper-rs =0.16.0` | Unlicense | whisper.cpp. | `whisper` |
| | `ort =2.0.0-rc.15` (load-dynamic) | MIT OR Apache-2.0 | ONNX Runtime, loaded at run time. | `onnx` |
| | `libloading =0.9.1` | ISC | Loading the LiteRT (TensorFlow Lite) library at run time. | `tflite` |
| | `serde_json =1.0.157` | MIT OR Apache-2.0 | Reading a model's `tokenizer.json`. | `tflite` |
| | `rustix =1.1.7` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Process groups and signals for the supervised worker, without `unsafe`. | Unix |
| `shruti-sankshep-sidecar` | `ring =0.17.14` | Apache-2.0 AND ISC | SHA-256 of a Sankshep part's packets (`compressedSha256`); already in the hub's build. | |
| | `opus =0.4.0` | MIT OR Apache-2.0 | Safe bindings to libopus, for the decoder sidecar binary only (a process apart from the hub). | `libopus` |
| | `opusic-sys =0.7.3` | BSD-3-Clause | Pins the libopus source the sidecar is built from (1.6.1, vendored, built with CMake). | `libopus` |
| `shruti-json` | `serde_json =1.0.157` | MIT OR Apache-2.0 | The JSON forms, written by hand per type. | |
| `shruti-engine-json` | `serde_json =1.0.157` | MIT OR Apache-2.0 | JSON in and out: the engine both JavaScript packages wrap. | |
| `shruti-wasm` | `wasm-bindgen =0.2.130` | MIT OR Apache-2.0 | The bridge to JavaScript. | |
| `shruti-node` | `napi =3.18.0`, `napi-derive =3.9.0` | MIT | The bridge to Node.js (Node-API), with Node's functions found at load time. | |
| | build: `napi-build =2.8.0` | MIT | The linker flags an addon needs on each platform. | |
| `shruti-server` | `getrandom =0.4.4` | MIT OR Apache-2.0 | Dictation ids nobody can guess. | `random-ids` (default) |
| `shruti-serve` | `tokio =1.55.0` | MIT | The async runtime, and the blocking pool the hub's calls run on. | |
| | `axum =0.8.9`, `hyper =1.13.1`, `hyper-util =0.1.22`, `tower =0.5.3` | MIT | HTTP/1.1 and HTTP/2, WebSocket and server-sent events on one listener. | |
| | `tonic =0.14.11`, `tonic-prost =0.14.11` | MIT | gRPC. | |
| | `prost =0.14.6` | Apache-2.0 | Protobuf messages. | |
| | `tokio-rustls =0.26.6`, `rustls =0.23.49`, `rustls-pki-types =1.16.0` | MIT OR Apache-2.0 (rustls: also ISC) | TLS. | |
| | `tokio-stream =0.1.19` | MIT | A channel as a response body. | |
| | `ring =0.17.14` | Apache-2.0 AND ISC | The console's content-security hash (already in the build through rustls). | |
| | `tonic-reflection =0.14.11` | MIT | gRPC reflection, so `grpcurl` needs no proto file. | |
| | `futures-util =0.3.34`, `serde =1.0.230`, `toml =1.2.3`, `serde_json =1.0.157`, `base64 =0.22.1`, `getrandom =0.4.4` | MIT OR Apache-2.0 | WebSocket halves, the config file, JSON messages, sound in JSON, session ids. | |
| | build: `tonic-prost-build =0.14.11`, `prost-build =0.14.6` | MIT / Apache-2.0 | The gRPC code, generated from `shruti.proto`. | |
| | build: `protoc-bin-vendored =3.3.0` | Apache-2.0 (protoc: BSD-3-Clause) | So a build needs no system `protoc`. | |
| | `kantha-core`, `kantha-client` 0.1.0-rc.1 (git, pinned commit) | MIT | Speaker turns: Kantha's resolver and its supervised sidecar client. The family's own library, not on crates.io yet, so it comes from `github.com/fahara02/symlab-kantha` at a pinned `rev` (the one repository `deny.toml` allows). Pure and std only; no dependency beyond Kantha's own crates. | `kantha` |
| `shruti-place-ai` | `serde_json =1.0.157` | MIT OR Apache-2.0 | The question's schema and the model's answer. | |
| | `ureq =3.6.0`, `rustls =0.23.49` | as above | Calling the model's API. | `anthropic` or `openai` |
| `shruti-setu` | `tungstenite =0.29.0` (no TLS feature) | MIT OR Apache-2.0 | A blocking WebSocket client for streaming recognisers. | |
| | `rustls =0.23.49` (ring), `rustls-platform-verifier =0.7.1` | Apache-2.0 OR ISC OR MIT (verifier: MIT OR Apache-2.0) | TLS under the socket, with the system's trusted roots. | |
| | `serde_json =1.0.157`, `data-encoding =2.11.1` | MIT OR Apache-2.0 / MIT | Streaming services' JSON messages; sound as base64. | |
| `shruti-bench` | `serde =1.0.230`, `toml =1.2.3`, `serde_json =1.0.157` | MIT OR Apache-2.0 | The manifest and the report. | |
| `shruti-tula` | `kantha-core` 0.1.0-rc.1 (git, pinned commit) | MIT | The diarization error rate, as Kantha scores it. | `kantha` |
| | dev: `serde_json =1.0.157` | MIT OR Apache-2.0 | Reading the shared DER vectors in the tests. | tests |

Crates these pull in are under the same family of licences (MIT, Apache-2.0, ISC, BSD, Unicode-3.0, Zlib); `ring`
is Apache-2.0 AND ISC. Three permissive licences outside that family appear, none of them linked into any crate on
Linux x86-64: `webpki-root-certs` (CDLA-Permissive-2.0, a root-certificate list `rustls-platform-verifier` links on
some other platforms), and, at build time only through `sherpa-onnx-sys`'s download code, `webpki-roots`
(CDLA-Permissive-2.0) and `libbz2-rs-sys` (bzip2-1.0.6). With the archive given through `SHERPA_ONNX_ARCHIVE_DIR`
(see [models.md](models.md)), nothing is downloaded at build time. The full tree is `cargo tree -e normal --features ...` for the features you use.

## Not crates: runtimes and models

Speech models and the runtime libraries some engines load are never in the repository or the packages. They are
fetched from their publishers, pinned by revision and SHA-256, with their licences beside them, in
[models.md](models.md):

- ONNX Runtime (`libonnxruntime`), MIT, for the `onnx` engine.
- LiteRT 2.5.0 (`libLiteRt.so`, from Google's `ai-edge-litert` wheel), Apache-2.0, for the `tflite` engine.
- The sherpa-onnx WebAssembly build, Apache-2.0, for the lab page.
- The sherpa-onnx static library, Apache-2.0, linked by the `sherpa` feature, pinned by checksum in
  [models.md](models.md).

The lab's fonts (Archivo, Martian Mono, Bricolage Grotesque, Space Mono, Stardos Stencil) are under the SIL Open Font
License 1.1, with each licence text beside its font.

## The browser package and the lab

`@fhr-den/symlab-shruti` ships the core as WebAssembly with no JavaScript dependencies. The lab page uses
`@fhr-den/symlab-ison` (MIT, Symlab's own sound capture) and builds with `esbuild` (MIT).

## Why so few

Every dependency is code that can fail in ways Shruti cannot promise against. So the core has none, each edge has
the smallest set that does its job well, and anything heavy (a TLS stack, a model runtime, an async runtime) sits
behind a feature or in its own crate, so you pay only for what you use.
