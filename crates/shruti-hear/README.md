# shruti-hear

How a recogniser plugs into Shruti.

One small trait, `Recognise`, and a contract suite any implementation can run to prove it behaves: it answers
within its budget, forces the language, never throws. A `Driver` does a dictation's wishes with the recognisers,
placer and clock you give it. With the `http` feature, `HttpRecogniser` talks to any Whisper-style transcription
service (OpenAI-compatible, whisper.cpp, faster-whisper), with word times and an idempotency key.

## Part of Symlab Shruti

Shruti turns speech into filled-in forms without putting words in anyone's mouth. The whole story, the
guarantees and a demo that runs in your browser: <https://github.com/fahara02/symlab-shruti>.

**Not certified, not a medical device, no claim of compliance with any standard.** Version 0.x: the interface may
still change between minor versions.

MIT licence.
