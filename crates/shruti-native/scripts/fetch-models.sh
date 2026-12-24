#!/bin/sh
# Fetches the models of the real-model tests from their publishers, at pinned URLs, checks each
# file's SHA-256 before it is used, and unpacks them into one folder (default target/models).
# The models are third-party: see docs/models.md for each one's source, revision and licence.
# Never commit a model file.
#
# Usage: sh crates/shruti-native/scripts/fetch-models.sh [folder]
set -eu

folder=${1:-${SHRUTI_MODELS:-target/models}}
mkdir -p "$folder"

# fetch <file name> <url> <sha256>: downloads once, checks the checksum every time.
fetch() {
  name=$1 url=$2 sum=$3
  if [ ! -f "$folder/$name" ]; then
    curl -fsSL --retry 3 -o "$folder/$name.part" "$url"
    mv "$folder/$name.part" "$folder/$name"
  fi
  found=$(sha256sum "$folder/$name" | cut -d' ' -f1)
  if [ "$found" != "$sum" ]; then
    echo "checksum mismatch for $name: expected $sum, found $found" >&2
    rm -f "$folder/$name"
    exit 1
  fi
  echo "ok $name"
}

fetch sherpa-onnx-moonshine-tiny-en-int8.tar.bz2 \
  https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-moonshine-tiny-en-int8.tar.bz2 \
  d5fe6ec4334fef36255b2a4010412cad4c007e33103fec62fb5d17cad88086f2
fetch silero_vad.onnx \
  https://github.com/snakers4/silero-vad/raw/v6.2/src/silero_vad/data/silero_vad.onnx \
  1a153a22f4509e292a94e67d6f9b85e8deb25b4988682b7e174c65279d8788e3
fetch ggml-tiny.en.bin \
  https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-tiny.en.bin \
  921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f
fetch onnxruntime-linux-x64-1.31.1.tgz \
  https://github.com/microsoft/onnxruntime/releases/download/v1.31.1/onnxruntime-linux-x64-1.31.1.tgz \
  c849e36a1ef3e22d4ff217b9d1ce4a3cf5b9467b975610913ae959ad5b16bdc9

if [ ! -d "$folder/onnxruntime-linux-x64-1.31.1" ]; then
  tar -xzf "$folder/onnxruntime-linux-x64-1.31.1.tgz" -C "$folder"
fi
if [ ! -d "$folder/sherpa-onnx-moonshine-tiny-en-int8" ]; then
  tar -xjf "$folder/sherpa-onnx-moonshine-tiny-en-int8.tar.bz2" -C "$folder"
fi
echo "models ready in $folder"
