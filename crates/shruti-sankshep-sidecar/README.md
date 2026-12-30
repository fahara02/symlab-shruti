# shruti-sankshep-sidecar

Sankshep is the optional compressed sound path of Symlab Shruti. It is off by default and gated
(see `docs/sankshep.md`). Sankshep uses the Opus codec: on a weak link a browser may send a part
as Opus packets, encoded once on the device, instead of 16-bit PCM.

This crate holds what the hub needs for it, with no C in the hub:

- `Decoder`: the hub's side of the decoder sidecar. The sidecar is a separate process that
  decodes a part's packets with a pinned libopus. The hub starts it, keeps each part's deadline,
  and replaces it when it crashes, hangs or breaks the protocol, within a restart budget and with
  a growing pause between failed starts.
- `wire`: the sidecar's protocol on its stdin and stdout.
- `ogg`: the Ogg file a part's packets are kept in, unchanged, and their digest
  (`compressedSha256`).
- `fake`: the fake codec all Sankshep tests share.

Two binaries:

- `shruti-sankshep-sidecar`: the real decoder. Build it with `--features libopus`. That builds
  libopus 1.6.1 from the source vendored in `opusic-sys` (needs CMake and a C compiler). It says
  `libopus 1.6.1` when ready, which a hub can pin (`[sankshep] pinned`). Built without the
  feature, it refuses to start.
- `shruti-sankshep-fake`: speaks the protocol with the fake codec and misbehaves on purpose, for
  tests.
