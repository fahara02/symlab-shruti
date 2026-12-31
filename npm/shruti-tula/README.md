# @fhr-den/symlab-shruti-tula

Tula, the scorer of [Symlab Shruti](https://github.com/fahara02/symlab-shruti): how far a recogniser's words are from a
reference transcript. Pure JavaScript with no dependencies, and exactly the numbers of the `shruti-tula` Rust crate:
both are checked against the same vectors. Everything runs on your own machine; nothing is sent anywhere.

- **Normalised the same way, both sides.** Lowercase, punctuation stripped (Latin marks and the Bengali danda `।` and
  double danda `॥`), whitespace folded, Bengali digits `০`–`৯` mapped to ASCII or back when asked. Zero-width
  characters are dropped and the Bengali letters with two canonical spellings are folded to one.
- **Numbers as digits, when asked.** With `{ numbers: "digits" }` numbers written in digits or in English or Bengali
  words become canonical ASCII digits on both sides, so "twenty-five", "25", "২৫" and "পঁচিশ" are one word:
  "two hundred and five" is `205`, "one point five" `1.5`, "a hundred" `100`, "1,500" `1500`, "দুই হাজার পাঁচশ"
  `2500`, "সাড়ে তিন" `3.5`, "দেড়শ" `150`, "তিন দশমিক পাঁচ" `3.5`. Units stay: "পাঁচশ কিলোমিটার" is
  `500 কিলোমিটার`. Ordinals are left as words; every rule, word list and ambiguity is in the crate docs.
- **Word and character error rates** as whole-number ratios, rounded once to thousandths (`werPermille`), with the
  alignment. Ties always break the same way (diagonal, then deletion, then insertion), so the alignment never changes.
- **Key terms apart**, because rare words matter most: multi-word terms matched as word sequences, with the terms
  missed and the false alarms.
- **A corpus**: micro-averaged sums and the worst utterances.
- **Limits**: more than 20,000 words (or characters, for CER) in a text is refused with a `TulaError`.

```js
import { score, cer, keyterms, Corpus } from "@fhr-den/symlab-shruti-tula";

const s = score("the train to New York leaves at ৫", "the train to new work leaves at 5", { digits: "ascii" });
s.werPermille; // 125
s.alignment;   // [["=", "the"], ["=", "train"], ["=", "to"], ["=", "new"], ["~", "york", "work"], ...]
keyterms("the train to New York", "the train to new work", ["New York"]).missed; // ["New York"]
```

Empty texts: two empty texts score 0; an empty reference with words heard has no rate (`werPermille` is `null`); an
empty hypothesis scores 1000.

## Diarization (DER)

Who spoke when, scored: the diarization error rate of a hypothesis against a reference, with exactly the numbers of
the `kantha-core` Rust crate (both are checked against the same vectors). Everything is in whole samples.

- **DER = (missed + false alarm + confusion) / scored reference speech**, as in the NIST evaluations. Overlapped
  reference speech counts once per speaker, or is left out with `skipOverlap`.
- **The best one-to-one mapping** of speakers, exact (not greedy), so names never matter: a hypothesis calling the
  speakers `S1` and `S2` scores against `interviewer` and `guest`. Up to 12 speakers on the smaller side and 1024 on
  the larger.
- **A collar** of `collarSamples` around every reference boundary is not scored (4000 is a quarter second at 16 kHz).
- **RTTM** read straight to samples: seconds are decimal text rounded half up, never floats. A bad line is refused
  with a `DerError` naming the line and the problem.

```js
import { parseRttm, der, derPermille, derPlus } from "@fhr-den/symlab-shruti-tula";

const reference = parseRttm(refText, { file: "interview", sampleRate: 16000 });
const hypothesis = parseRttm(hypText, { file: "interview", sampleRate: 16000 });
const d = der(reference, hypothesis, { collarSamples: 4000 });
derPermille(d); // thousandths, half up; null when the reference is empty but the hypothesis is not
d.mapping;      // [["guest", "S2"], ["interviewer", "S1"]]
```

Counts are Numbers; only past `Number.MAX_SAFE_INTEGER` samples do they come back as BigInt. `derPlus` sums scores for
a corpus.

## The command line

```sh
npx tula <folder | file.jsonl | file.json> [--digits keep|ascii|bengali] [--numbers keep|digits] [--keep-case] [--keep-punctuation] [--worst N] [--json]
```

Each utterance is `{ "id", "reference", "hypothesis", "keyterms"?: [...] }`. A folder is read file by file (`*.json`
holding one utterance or an array, `*.jsonl` one per line). It prints each utterance's WER, CER and key terms found,
then the corpus WER, CER, key-term recall and the worst utterances; `--json` prints it all as JSON.

## The Sankshep gate

Sankshep (the Opus codec on the speech path, off by default) is switched on only after this gate passes on the
benchmark clips:

```sh
npx sankshep-gate --clips <folder of .wav> --references <file.jsonl | folder> --recogniser "<command>" \
  [--ffmpeg ffmpeg] [--bitrates 24,32] [--max-wer-rise 0.5] [--work <dir>] [--json]
```

Each clip is encoded with ffmpeg (libopus, mono, 16 kHz, 20 ms frames) at each bitrate and decoded back with libopus;
the recogniser command hears the original and every copy (it is run with the WAV's path appended, or put where `{wav}`
stands, and prints the transcript). References are `{ "id", "reference", "keyterms"?: [...] }`, `id` being the WAV's
name without `.wav`. It prints per clip and overall WER, CER and key-term recall, each bitrate's rise against PCM in
percentage points, and PASS when no bitrate raises the overall WER by more than `--max-wer-rise` and none lowers
key-term recall. Exit code 0 pass, 1 fail, 2 a usage or tool error. The tool keeps no clips and calls nothing itself:
the recogniser command decides what it calls.
