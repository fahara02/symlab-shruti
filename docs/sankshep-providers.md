# Sankshep: which recognisers take Ogg Opus

Sankshep is the hub's optional compressed sound path (see [sankshep.md](sankshep.md)). It uses
the Opus codec. The hub may send a Sankshep part's Ogg file straight to a recogniser instead of
the decoded samples, but only when that endpoint's own documentation says it takes Ogg Opus.
Each recogniser declares the formats it takes in its `accepts` list. The defaults the hub ships
come only from the findings below.

The documentation was read on 2026-12-30. Check it again before you widen a list: a provider may
change what it accepts.

| Recogniser (`kind`) | Endpoint | Takes Ogg Opus | Default `accepts` |
|---|---|---|---|
| `scribe` | ElevenLabs speech to text, batch: `POST /v1/speech-to-text` | yes | `["pcm16", "ogg-opus"]` |
| `scribe-realtime` | ElevenLabs speech to text, realtime: `wss://…/v1/speech-to-text/realtime` | no (PCM or μ-law only) | PCM only (live stream) |
| `deepgram` | Deepgram pre-recorded: `POST /v1/listen` | yes | `["pcm16", "ogg-opus"]` |
| `openrouter` | OpenRouter chat completions with audio input | not stated for Opus | `["pcm16"]` |
| `soniox` | Soniox realtime: `wss://stt-rt.soniox.com/transcribe-websocket` | Ogg container yes, codec not stated | PCM only (live stream) |

## ElevenLabs Scribe, batch

- Pages read:
  - <https://elevenlabs.io/docs/api-reference/speech-to-text/convert>
  - <https://elevenlabs.io/docs/capabilities/speech-to-text>
- The API reference describes `file_format` as "The format of input audio. Options are
  'pcm_s16le_16' or 'other'". For `file` it says: "All major audio and video formats are
  supported."
- The capabilities page lists the supported audio formats as "AAC, AIFF, OGG, MP3, OPUS, WAV,
  FLAC, M4A, WebM". Its list of MIME types includes `audio/ogg` and `audio/opus`.
- Verdict: takes Ogg Opus. The hub sends it as the multipart `file` (`clip.ogg`, `audio/ogg`)
  and leaves `file_format` at its default, `other`.

## ElevenLabs Scribe, realtime

- Pages read:
  - <https://elevenlabs.io/docs/api-reference/speech-to-text/v-1-speech-to-text-realtime>
  - <https://elevenlabs.io/docs/developers/guides/cookbooks/speech-to-text/streaming>
- The audio format enum (`AudioFormatEnum`) lists only `pcm_8000`, `pcm_16000`, `pcm_22050`,
  `pcm_24000`, `pcm_44100`, `pcm_48000` and `ulaw_8000`. The default is `pcm_16000`. The cookbook
  converts audio to 16-bit PCM before sending.
- Verdict: no Ogg, no Opus. The live path always gets decoded PCM. A live streamer takes no
  `accepts` key.

## Deepgram

- Pages read:
  - <https://developers.deepgram.com/docs/supported-audio-formats>
  - <https://developers.deepgram.com/docs/encoding>
  - <https://developers.deepgram.com/reference/speech-to-text/listen-streaming>
- The supported formats page lists "MP3, MP4, MP2, AAC, WAV, FLAC, PCM, M4A, Ogg, Opus, WebM".
- The encoding page names "`ogg-opus`: The Opus audio codec encapsulated in the Ogg container
  format". For containerized audio it says to leave `encoding` out.
- Verdict: takes Ogg Opus, both pre-recorded and live. The hub's Deepgram recogniser is the
  pre-recorded one. It sends the Ogg file as the body with `Content-Type: audio/ogg` and no
  `encoding`, since the container says what it holds.

## OpenRouter

- Page read: <https://openrouter.ai/docs/guides/overview/multimodal/audio>
- Chat completions (`/api/v1/chat/completions`) "accepts any format string the provider
  supports … such as `aiff`, `aac`, `ogg`, `flac`, `m4a`, `pcm16`, or `pcm24`". The page also says
  not every model supports every format. The Responses API lists only `wav` and `mp3`.
- Verdict: Ogg is accepted only when the model behind it takes it, and Opus inside Ogg is not
  stated. The hub keeps OpenRouter on PCM and refuses `ogg-opus` in its `accepts`.

## Soniox

- Pages read:
  - <https://docs.soniox.com/stt/rt/real-time-transcription>
  - <https://docs.soniox.com/stt/async/async-transcription>
- Realtime with `"audio_format": "auto"` "can automatically detect common container formats from
  stream headers", among them "aac, aiff, amr, asf, flac, mp3, ogg, wav, webm". The raw formats are
  PCM (`pcm_s16le` and others), `mulaw` and `alaw`. There is no raw Opus.
- The async file API lists "aac, aiff, amr, asf, flac, mp3, ogg, wav, webm, m4a, mp4".
- Verdict: the Ogg container is accepted, but the codec inside it is not stated. The hub's Soniox
  recogniser is a live streamer of PCM and takes no `accepts` key.

## Changing a list

`accepts` sits on a recogniser's section in the config:

```toml
[recognisers.scribe]
kind = "scribe"
key_env = "SCRIBE_KEY"
accepts = ["pcm16"]            # never send this endpoint Ogg, whatever its documentation says
```

A list must hold `pcm16`, because every recogniser can be sent decoded samples. The hub refuses
`ogg-opus` for a kind whose documentation above does not list it.
