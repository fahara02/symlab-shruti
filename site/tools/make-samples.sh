#!/bin/sh
# Makes the lab's two sample clips (site/src/samples/*.mp3) with Piper, an offline text-to-speech engine. They are
# synthesized voices: no person recorded them. Run in a Debian container from the repository root:
#
#   apt-get install -y ffmpeg python3-venv && sh site/tools/make-samples.sh
#
# Voices (downloaded once into $WORK): en_US-ljspeech-medium, trained on the LJ Speech corpus (public domain), and
# en_US-libritts_r-medium, trained on the LibriTTS-R corpus (CC BY 4.0). Output: 16 kHz mono MP3, 40 kbit/s.
set -eu
WORK=${WORK:-/tmp/make-samples}
OUT=${OUT:-site/src/samples}
mkdir -p "$WORK" "$OUT"
[ -x "$WORK/venv/bin/python" ] || python3 -m venv "$WORK/venv"
"$WORK/venv/bin/pip" -q install piper-tts==1.3.0
base=https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US
for voice in ljspeech/medium/en_US-ljspeech-medium libritts_r/medium/en_US-libritts_r-medium; do
  name=$(basename "$voice")
  [ -f "$WORK/$name.onnx" ] || {
    curl -fsSL "$base/$voice.onnx" -o "$WORK/$name.onnx"
    curl -fsSL "$base/$voice.onnx.json" -o "$WORK/$name.onnx.json"
  }
done

say() { # voice speaker text wav
  if [ "$2" = "-" ]; then echo "$3" | "$WORK/venv/bin/python" -m piper -m "$WORK/$1.onnx" -f "$4"
  else echo "$3" | "$WORK/venv/bin/python" -m piper -m "$WORK/$1.onnx" -s "$2" -f "$4"; fi
}

# A name, a pause of 1.3 s (the page cuts a part at a pause), then a wish.
clip() { # name voice speaker first second
  say "$2" "$3" "$4" "$WORK/$1-a.wav"
  say "$2" "$3" "$5" "$WORK/$1-b.wav"
  ffmpeg -loglevel error -y -i "$WORK/$1-a.wav" -i "$WORK/$1-b.wav" -filter_complex \
    "[0:a]aresample=16000,apad=pad_dur=1.3[a];[1:a]aresample=16000[b];[a][b]concat=n=2:v=0:a=1,loudnorm=I=-18:TP=-2[o]" \
    -map "[o]" -ar 16000 -ac 1 "$WORK/$1.wav"
  ffmpeg -loglevel error -y -i "$WORK/$1.wav" -codec:a libmp3lame -b:a 40k -ar 16000 -ac 1 "$OUT/$1.mp3"
}

clip maya en_US-ljspeech-medium - "My name is Maya." "My wish is a calm year, with more time for the people I love."
clip leo en_US-libritts_r-medium 14 "Hi, I'm Leo." "I wish for long walks, good books, and fewer late nights."
ls -l "$OUT"
