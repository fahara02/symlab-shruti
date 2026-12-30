# shruti-nighantu

Nighantu, the term matcher. Recognisers mishear the rare words of a domain: product names, place names, machine
parts, people's names, said in Bengali, English or Bengali written in Latin letters. Given the recognised text and
your list of terms, Nighantu finds the spans that are probably one of those terms and proposes candidates with
scores. It never changes the text: what to do with a proposal (ask the person, for one) is yours to decide.

Pure and deterministic: the same lexicon and text give the same proposals on every machine, whatever order the terms
came in; scores are whole thousandths; nothing reads the clock or a random source. A JavaScript port with the same
results is in `npm/shruti-nighantu`, checked against `tests/vectors.json`.

```rust
use shruti_nighantu::{FindSettings, Kind, Lexicon, Term};

let terms = vec![
    Term { id: "city-dhaka".into(), text: "Dhaka".into(), ..Term::default() },
    Term { id: "part-gearbox".into(), text: "Gearbox".into(), ..Term::default() },
];
let lexicon = Lexicon::new(&terms)?;
let found = lexicon.find("আমি ঢাকা যাব, the gearbx hums", &FindSettings::new())?;
assert_eq!(found[0].term_id, "city-dhaka");
assert_eq!(found[0].kind, Kind::Transliterated);
assert_eq!(found[1].span, (18, 24)); // characters of the text as given
assert_eq!(found[1].kind, Kind::Edit { distance: 1 });
# Ok::<(), shruti_nighantu::NighantuError>(())
```

## Layers and scores (permille)

| Kind | When | Score |
|---|---|---|
| `Exact` | the words as written are the term's | 1000 |
| `Folded` | equal once case, Latin diacritics, apostrophes, Bengali digits and spellings, and spacing are folded | 950 |
| `Edit { distance }` | `d` edits apart (Damerau–Levenshtein, adjacent transpositions) over units, a letter with its Bengali signs; none below 4 units, 1 for 4–6, 2 from 7 | 900 − ⌊1000·d / L⌋ |
| `Phonetic` | the same sound key (a consonant skeleton, see `sound_key`), same script | 450 + 50·min(K, 6) |
| `Transliterated` | the same sound key, one side Bengali and one Latin (see `transliterate`) | 900 − ⌊1000·d / L⌋ on the Latin spellings within the threshold, else as `Phonetic` |

A term of `k` words is compared with runs of `k − 1` to `k + 1` words, joined, so "bright line pro" finds
"Brightline Pro" and "gear box" finds "Gearbox". Overlapping spans are settled by score, then the longer span, then
the earlier one; each proposal keeps the next candidates for the same span (`others`). `FindSettings` sets the
minimum score (600), the most proposals (32) and others (3), and which layers run.

## Numbers, units and patterns

Numbers (ASCII or Bengali digits, one decimal part: `2.5`, `৫০০`), patterns of counts (`1+0+1`) and the units right
after a number (`500 mg`, `500mg`, `৫০০ মি.গ্রা.`, `৩টা`; the table is `DEFAULT_UNITS`, and `Lexicon::with_units`
adds more) are fixed words: never matched loosely. Edit and sound matches need the same fixed words on both sides
(`turbin-7` finds `Turbine-7`, `turbine 8` finds nothing, `2 5` is not `25`), and the fixed words right after a
proposal (or, when none, right before it) come with it in `attached`, exactly as written.

## Priors

`Term::prior` (0 by default) ranks candidates of the same span right after the score; with
`FindSettings::prior_band_permille`, candidates within that band of the best score rank by prior first.

## Where it runs

Mainly on the host, over committed text. A hub may later ask about a near miss as a question (off unless turned on);
the crate is ready for that: no input or output, no state between finds, bounded work.

## Limits

At most 50,000 terms, 16 aliases a term, 100 characters an id or spelling, 6 words a spelling, 10,000 words a
text and 64 extra units of at most 16 characters; past them `NighantuError` says which. `Lexicon::find_counted` also gives the `Work` done: the edit layer only
looks at spellings within 2 units of a window's length, turns most away with one 64-bit test and bands each distance
to its threshold.
