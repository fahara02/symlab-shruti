# Fuzz targets

Every decoder and parser that reads bytes from outside has a target here. The folder is a cargo
workspace of its own (excluded from the main one) and is never published.

| Target | What it reads | Checks beyond "no panic" |
|---|---|---|
| `journal_events` | a journal's bytes (`decode_events`), then replay, history, rebuild and a few steps | bytes that decode are the canonical encoding of what they decode to |
| `journal_recovery` | journal records of any bytes, then a hub starting on them (recovery) and ticking | |
| `journal_file` | a file journal's file of any bytes: records, trim, read back | trimming keeps every whole record |
| `settings_json` | settings in JSON (`read_settings`), checked, then a dictation started from them | |
| `command_json` | a command and a wish answer in JSON, then a step with the command | what reads writes back to the same value |
| `server_config_toml` | the server's config file (`config::check`) | |
| `bench_manifest` | a bench manifest in TOML or JSON, and a WAV file | |
| `native_protocol` | the native worker protocol: one message, then a stream | a message that reads writes back to the same bytes |
| `client_frame` | a client's JSON message, binary sound message, request headers, dictation id | an id reads as itself |
| `grpc_envelope` | a gRPC client envelope (prost), then the hub's message | |
| `hub_session` | a client's whole conversation through the JSON protocol, with the hub ticking | |

Run them with a nightly toolchain, [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) and perl
(for the seed corpus):

```sh
rustup toolchain install nightly
cargo install cargo-fuzz
fuzz/run.sh 300 3          # every target for 5 minutes, 3 at a time
fuzz/run.sh 60 1 hub_session   # one target
```

`run.sh` seeds each corpus from the repository's golden files (`crates/*/tests/golden`) and
examples, keeps the corpora in `fuzz/corpus/`, and puts any crash in `fuzz/artifacts/<target>/`.
To replay one crash: `cargo +nightly fuzz run <target> fuzz/artifacts/<target>/<file>`.
