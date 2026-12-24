# shruti-native

Local speech models for Shruti, in a supervised worker process.

sherpa-onnx (`sherpa`), whisper.cpp (`whisper`), ONNX Runtime (`onnx`) and TensorFlow Lite / LiteRT (`tflite`)
run in a separate process. A crash, an abort, a hang or a garbled answer comes back as a result, and the worker is
started again; your program carries on. Models are fetched from their publishers, pinned by checksum, never
bundled.

## Part of Symlab Shruti

Shruti turns speech into filled-in forms without putting words in anyone's mouth. The whole story, the
guarantees and a demo that runs in your browser: <https://github.com/fahara02/symlab-shruti>.

**Not certified, not a medical device, no claim of compliance with any standard.** Version 0.x: the interface may
still change between minor versions.

MIT licence.
