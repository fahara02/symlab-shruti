# The quality bench

`shruti-bench` plays recorded test clips through recognisers and reports how good each is, per
language, so a host can choose which recogniser comes first in a language's order. It is a library
and a binary of the same name.

Not certified, not a medical device, no claim of compliance with any standard. The bench measures
recognisers on the clips you give it; it says nothing about clips it has not heard.

## What it measures

For each recogniser and language:

| Column | What it is |
|---|---|
| WER | Word error rate: substitutions, deletions and insertions of an alignment of the words heard with the words said, per word said. Insertions can take it past 100 %. |
| decisive errors | Edits that touch a decisive word (a side, a negation, a number), per decisive word said. A substitution counts when either word is decisive. |
| decisive dropped | Decisive words said and not heard, per decisive word said. A dropped "not" turns a comment into its opposite, so it is shown on its own. |
| ms/s mean, p95 | Milliseconds of hearing per second of sound, the mean and the 95th percentile (nearest rank), over clips that were heard. |
| refused, timed out, failed | Clips the recogniser refused, ran out of budget on, or failed otherwise (unavailable, crashed, broken answer, error). |

A hearing that fails counts every word said as deleted, so a recogniser that refuses everything is
never better than one that hears. Rates are kept in thousandths (`wordErrorPermille` and so on in
the JSON); the table shows them as percentages with one decimal.

**Before comparing**, both texts go through the language's own comparison, the same the core uses
when two hearings disagree: `shruti_core::normal_form` (lower case, punctuation around a word
removed) and `Language::compared_form` (a word of a group of equivalents becomes the group's first
word, so "18" and "eighteen" match). A word of punctuation alone, such as a dash, is left out.

**Decisive words** are the language's `decisive` list, and every word holding a digit unless
`digits_are_decisive = false`. A word is decisive when its normal form or its compared form is.

**The order.** For each language the report lists the recognisers from best to worst: fewest
decisive words dropped, then fewest decisive errors, then the lowest word error rate, then the
fewest failures, then the fastest at the 95th percentile. It is a suggestion for the recognisers of
`SettingsDraft`; a host may weigh speed or cost differently.

## The manifest

TOML, or JSON when the file ends in `.json`. Unknown keys are refused, and every problem is named at
once by its place (`clips[2].sound: not one channel`), never with a word of a transcript.

```toml
[bench]
budget_ms = 30000              # time each hearing has, unless a recogniser says otherwise

[[languages]]
code = "en"
words = ["valve", "inspection"]          # sent to recognisers as the word list
decisive = ["left", "right", "not", "no"]
digits_are_decisive = true               # the default
equivalents = [["18", "eighteen"], ["left", "l"]]

[[clips]]
name = "valve-1"
sound = "clips/valve-1.wav"    # from the manifest's folder
language = "en"
said = "The valve is not open."

[recognisers.moonshine]
kind = "native"
worker = "/opt/shruti/shruti-native-worker"
arguments = ["--engine", "moonshine", "--languages", "en", "--threads", "4",
  "--preprocessor", "models/preprocess.onnx", "--encoder", "models/encode.int8.onnx",
  "--uncached-decoder", "models/uncached_decode.int8.onnx",
  "--cached-decoder", "models/cached_decode.int8.onnx", "--tokens", "models/tokens.txt"]
environment = {}
start_seconds = 120            # time to load the model; not counted as hearing
sample_rate_hz = 16000         # the default
budget_ms = 20000
languages = ["en"]             # every language unless set

[recognisers.hosted]
kind = "http"
url = "https://speech.example"
model = "small"
key_env = "BENCH_SPEECH_KEY"   # the variable that holds the key; only the binary reads it
allow_plain_http = false
```

A native recogniser's arguments are those of `shruti-native-worker` (see [native.md](native.md)); an
HTTP recogniser is `shruti-hear`'s `HttpRecogniser` (see [recognisers.md](recognisers.md)).

## Clips

Each clip is a 16-bit PCM mono WAV file at 8 to 192 kHz. A clip at another rate than its recogniser
takes is changed to that rate by straight lines between neighbouring samples, in whole numbers
only, before the clock starts. There is no low-pass filter: going down, sound above half the new
rate folds back into the clip. Record test clips at the recogniser's rate, or above it by a whole
factor, when it matters.

Good test clips say what your speakers say: the decisive words of your languages in the places they
fall, numbers as they are spoken, a negation in the middle of a sentence. A clip of silence with
`said = ""` checks that a recogniser does not invent words; its insertions count, though the word
error rate of that clip alone has no words to be divided by.

## Running it

```sh
shruti-bench bench.toml --json report.json   # table on stdout, JSON in report.json
shruti-bench bench.toml --check              # checks everything, starts nothing
```

Exit codes: 0 done, 2 a problem with the command line or the manifest (named on stderr), 1 the
report could not be written. Each recogniser hears every clip of its languages, one clip at a time,
recogniser after recogniser. A table looks like this (the numbers are an example):

```text
language recogniser       clips     WER decisive decisive   ms/s   ms/s refused timed failed
                                           errors  dropped   mean    p95         out
en       hosted               2   11.1%    50.0%    50.0%     31     40       0     0      0
en       moonshine            2    0.0%     0.0%     0.0%     88     95       0     0      0

order for en: moonshine, hosted
```

The JSON report holds the same rows (`rows`), the order per language (`order`), and every hearing
(`hearings`): recogniser, clip, language, outcome, counts, length of the clip, time taken.

## Privacy

Neither the table, the JSON report, a problem nor a `Debug` form holds sound or a word said or
heard: only counts, times and the names of clips, languages and recognisers. Name clips
accordingly. Keys come from environment variables and are never shown.

## As a library

<!-- sketch -->
```rust
use shruti_bench::{Bench, Entrant, Manifest, manifest::Format, run};
use shruti_hear::SystemClock;

fn measure(text: &str, recogniser: Box<dyn shruti_hear::Recognise>) -> Result<String, Vec<String>> {
    let manifest = Manifest::parse(text, Format::Toml).map_err(|problem| vec![problem])?;
    let bench = Bench::check(&manifest, &|path| std::fs::read(path))?;
    let mut entrants = [Entrant::new("mine", 30_000, recogniser)];
    Ok(run(&bench, &mut entrants, &SystemClock::new()).table())
}
```

`shruti_bench::entrants::plans` makes entrants from a manifest's recognisers; a host or a test may
bring its own, such as `shruti-hear`'s `ScriptedRecogniser`. The clock is injected, so tests time
hearings on a `FakeClock`.

## Testing

```sh
cargo test -p shruti-bench
```

runs the alignment and metric tests, a whole bench with scripted recognisers, and the binary against
a fake HTTP server on this computer. The real-model test is ignored by default; it runs Moonshine
(tiny, English) in a `shruti-native` worker on the test speech that comes with the model, the 8 kHz
clip changed to 16 kHz by the bench:

```sh
sh crates/shruti-native/scripts/fetch-models.sh target/models
cargo build -p shruti-native --features sherpa --bin shruti-native-worker
SHRUTI_MODELS=target/models cargo test -p shruti-bench --test models -- --ignored --nocapture
```

The model and its test speech are third-party; see [models.md](models.md).
