# Sankshep: the compressed sound path

Sankshep (Bengali and Sanskrit for "abridgement") is an optional way for a browser to send a part
of a dictation in compressed form. Sankshep uses the Opus codec: 20 ms packets, mono, 16 kHz, at
24 to 32 kbit/s, encoded once on the device by WebCodecs.

**It is off by default everywhere and gated.** Do not turn it on until the gate below has passed
with real recognisers. The default stays 16-bit PCM at 16 kHz, and `soundSha256` is defined over
that PCM.

## When it is used

Sankshep is used only when the link is weak or the backlog of unconfirmed sound grows. The browser
decides once per part, at the part's first sample, and never switches in the middle of a part.
Three things must all be true:

1. the browser package's `sankshep` option is on;
2. the hub's welcome said `sankshep: true` (its `[sankshep] enabled = true`);
3. Ison said at the start of the capture that it can encode (its `sankshep` mark with
   `codec: "opus"`). Without WebCodecs Opus, Ison falls back to PCM.

## Why each part is encoded whole

A part must decode to exactly its own samples. Its Ogg file must also stand on its own, for the
archive and for recognisers that take files. Opus keeps state between packets and looks a little
ahead, so the unit of encoding is one part. Each part gets a fresh encoder, its pre-skip is known,
and its end is trimmed.

The cut is decided in the browser package's shared worker, after the samples have arrived.
WebCodecs is not available in a shared worker, so the shared worker asks Ison's capture worker
(a dedicated worker) to encode the finished part. It sends the request over the capture port it
already holds. A Sankshep part therefore goes whole at its cut, with no live words for it, which
suits a weak link.

## In the browser

The page turns it on in two places. It sets the browser package's option, `sankshep: true` or
`{ backlogMs, weakLink, force, encodeTimeoutMs }`, and it starts Ison with `sankshep: true`.

The shared worker chooses each part's codec at the part's first sample, with Ison's `chooseCodec`
policy. It picks Opus in two cases, unless `force` says otherwise:

- the link is weak: down, 16 or more sends out, or back within the last 30 s;
- unfinished parts hold `backlogMs` of sound (default 10 s).

Ison's start mark may arrive after the first frames. The capture's first part then goes as PCM.

- While a Sankshep part is open, its samples go into the device journal as PCM rows, as always,
  so a crash loses nothing. They are not sent live.
- At the cut, Ison encodes the part. The packets go into one sealed `sankshep` row beside the PCM
  rows. The part's sound is then sent whole (`codec: "opus"`) and followed by its cut. Nothing
  sent later overtakes it.
- A part is sent one way only: as Sankshep, or as its PCM, never both. This holds for live sends
  and for sends from the journal after a reconnect or a re-home.
- In these cases the browser sends the part's PCM instead:
  - Ison answers `codec: "pcm"`;
  - no answer comes in time;
  - it is the last part at a stop (Ison answers nothing after its end);
  - the hub refuses the part with `sankshep not decoded`. After that refusal the dictation sends
    no more Sankshep parts.
- A re-home moves `sankshep` rows like any other row, renumbered and sealed again.

## At the hub

```toml
[sankshep]
enabled = false                                  # off by default
decoder = "/usr/local/bin/shruti-sankshep-sidecar"
pinned = "libopus 1.6.1"                         # refuse a sidecar that names another decoder
timeout_ms = 5000                                # one part's decode
restarts_max = 5                                 # sidecar starts a minute
store_bytes_max = 67108864                       # packets kept for hearing and forwarding
```

- **Decoding.** Decoding happens in a sidecar process, `shruti-sankshep-sidecar`, from the crate
  of the same name, built with `--features libopus`. It links libopus 1.6.1, built from the source
  that `opusic-sys` vendors, through the `opus` crate. No C runs in the hub, and libopus is not
  in shruti-core.
  - The hub supervises the sidecar as it does native workers: it starts it at the first part,
    gives each part a deadline, and replaces a sidecar that crashes, hangs or breaks the protocol.
  - Starts are budgeted per minute, with a growing pause between failed starts.
  - A sidecar that names another decoder than `pinned` is refused, so `soundSha256` always comes
    from the pinned decoder.
- **Into the engine.** The decoded samples reach the engine as an ordinary `sound`. The core does
  not know Sankshep exists. A part the hub cannot decode is refused, and the client sends that part
  again as PCM.
- **Kept, never re-encoded.** The packets are kept as received, beside the part. A heard part that
  `forward_sound` sends to the host goes as its Ogg file (`audio/ogg; codecs=opus`), with
  `Shruti-Compressed-Sha256` and `Shruti-Sound-Sha256`. Its phrase carries `compressedSha256`
  (over the packets) and `soundSha256` (over the pinned decoder's samples).
- **Pass-through.** A recogniser gets the Ogg file instead of the samples only when its endpoint's
  documentation says it takes Ogg Opus, as declared in its `accepts` list. See
  [sankshep-providers.md](sankshep-providers.md).

### The sidecar's protocol

The sidecar talks over stdin and stdout, little-endian. Every message is a `u32` body length
followed by the body.

- **Ready.** Sent once, at start: UTF-8 `{"ready":true,"decoder":"libopus 1.6.1"}`.
- **Request.** `id u32 | pre_skip u32 | samples u32 | count u32 | count x (len u16 | bytes)`. At
  most 4 MiB.
- **Reply.** `id u32 | status u8 | n u32 | n x i16`:
  - status 0 means decoded: exactly `samples` samples, from the pre-skip on;
  - status 1 means refused: a bad packet, or too little sound.

  At most 2 MiB.

The sidecar leaves when stdin closes. stdout carries only the protocol. `shruti-sankshep-fake`
speaks the same protocol with the fake codec, for tests.

## The gate

Do not enable Sankshep anywhere until this gate has passed:

- **What is measured.** Tula scores the 6 benchmark clips encoded with ffmpeg at 24 and 32 kbit/s.
  The WER may rise by at most 0.5 percentage points absolute, and key-term recall must not drop.
  There are no real-provider calls beyond one scored pass.
- **Running it.** The host team runs it with real recognisers:

  ```sh
  npx sankshep-gate --clips <folder of WAV> --references <file.jsonl> \
    --recogniser "<command that prints the transcript of the WAV given last>"
  ```

  The tool lives in `npm/shruti-tula`. It encodes each clip with libopus at each bitrate, decodes
  it back, and has the recogniser hear the original and each copy. It prints WER, CER and key-term
  recall per clip and overall, with the rise in percentage points. It exits 0 on pass and 1 on
  fail.
- **The repository** holds no clips, and its tests call no provider.
