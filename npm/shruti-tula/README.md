# @fhr-den/symlab-shruti-tula

Tula, the scorer of [Symlab Shruti](https://github.com/fahara02/symlab-shruti): how far a recogniser's words are from a
reference transcript. Pure JavaScript with no dependencies, and exactly the numbers of the `shruti-tula` Rust crate:
both are checked against the same vectors. Everything runs on your own machine; nothing is sent anywhere.

- **Normalised the same way, both sides.** Lowercase, punctuation stripped (Latin marks and the Bengali danda `।` and
  double danda `॥`), whitespace folded, Bengali digits `০`–`৯` mapped to ASCII or back when asked. Zero-width
  characters are dropped and the Bengali letters with two canonical spellings are folded to one.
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

## The command line

```sh
npx tula <folder | file.jsonl | file.json> [--digits keep|ascii|bengali] [--keep-case] [--keep-punctuation] [--worst N] [--json]
```

Each utterance is `{ "id", "reference", "hypothesis", "keyterms"?: [...] }`. A folder is read file by file (`*.json`
holding one utterance or an array, `*.jsonl` one per line). It prints each utterance's WER, CER and key terms found,
then the corpus WER, CER, key-term recall and the worst utterances; `--json` prints it all as JSON.
