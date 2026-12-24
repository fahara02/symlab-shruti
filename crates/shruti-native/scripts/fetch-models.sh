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
fetch moonshine_tiny_5s_i8.tflite \
  https://huggingface.co/litert-community/moonshine-tiny/resolve/152d4b5527c532b79cf264a6cf414b7a07978c0b/moonshine_tiny_5s_i8.tflite \
  97abdeea122d579229091659c24c59d988c6419d453a200f6471241a53b9a9b9
fetch moonshine-tiny-tokenizer.json \
  https://huggingface.co/moonshine-ai/moonshine-tiny/resolve/390624ed33d594443aa4aa221f5b9f283b545b5a/tokenizer.json \
  6579793438bc4fbafffacf699169ff53e3769c5a0a0f5e71cdee8853e8130deb
# LiteRT 2.5.0 for Linux x64: the official Python wheel carries the C runtime libLiteRt.so, which
# the `tflite` feature loads at run time; only that one file is taken out of it.
fetch ai_edge_litert-2.5.0-cp312-cp312-manylinux_2_27_x86_64.whl \
  https://files.pythonhosted.org/packages/68/ea/3a8ed4e44849d5f5b8364073ed32ded4322b35c22bd1242c846860c53ad1/ai_edge_litert-2.5.0-cp312-cp312-manylinux_2_27_x86_64.whl \
  6d3ece7af6b2bb80442740f0c7f65da4947501528ff34bce819abe1ac0f8300c

if [ ! -d "$folder/onnxruntime-linux-x64-1.31.1" ]; then
  tar -xzf "$folder/onnxruntime-linux-x64-1.31.1.tgz" -C "$folder"
fi
if [ ! -d "$folder/sherpa-onnx-moonshine-tiny-en-int8" ]; then
  tar -xjf "$folder/sherpa-onnx-moonshine-tiny-en-int8.tar.bz2" -C "$folder"
fi
if [ ! -f "$folder/litert-2.5.0/libLiteRt.so" ]; then
  mkdir -p "$folder/litert-2.5.0"
  unzip -o -j -q "$folder/ai_edge_litert-2.5.0-cp312-cp312-manylinux_2_27_x86_64.whl" \
    ai_edge_litert/libLiteRt.so ai_edge_litert-2.5.0.dist-info/licenses/LICENSE \
    -d "$folder/litert-2.5.0"
fi
echo "models ready in $folder"

# The sherpa-onnx static library that the `sherpa` feature links. Its build script would download it from GitHub
# without a checksum; this pins it by the SHA-256 GitHub publishes for the release asset. Build with
#   SHERPA_ONNX_ARCHIVE_DIR=<folder>/sherpa-onnx-archives cargo build -p shruti-native --features sherpa
# so the checked copy is used and nothing is downloaded at build time.
mkdir -p "$folder/sherpa-onnx-archives"
case "$(uname -m)" in
  x86_64)
    sherpa_archive=sherpa-onnx-v2.0.4-linux-x64-static-lib.tar.bz2
    sherpa_sum=26b2dcc7d07885bf3d0662c656bd6f8bdd24f83dad024fead68b1571aba052ed ;;
  aarch64)
    sherpa_archive=sherpa-onnx-v2.0.4-linux-aarch64-static-lib.tar.bz2
    sherpa_sum=c0bf26fb6bee71201992fed8b331d5788041f95c5a38697f10d4926787502916 ;;
  *) sherpa_archive= ;;
esac
if [ -n "$sherpa_archive" ]; then
  archive_folder=$folder
  folder=$folder/sherpa-onnx-archives
  fetch "$sherpa_archive" "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.4/$sherpa_archive" "$sherpa_sum"
  folder=$archive_folder
  echo "export SHERPA_ONNX_ARCHIVE_DIR=$folder/sherpa-onnx-archives"
fi
