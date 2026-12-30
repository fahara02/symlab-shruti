# @fhr-den/symlab-shruti-nighantu

Nighantu, the term matcher of [Symlab Shruti](https://github.com/fahara02/symlab-shruti). Speech recognisers
mishear rare domain terms: product names, place names, machine parts, people's names, in Bengali, English and Bengali
written in Latin letters. Give Nighantu the recognised text and your list of terms; it finds the spans that are
probably one of them and proposes candidates with scores. It never rewrites the text: you decide what to do with a
proposal (ask the person, for one).

Pure JavaScript with no dependencies, and exactly the results of the `shruti-nighantu` Rust crate: both are checked
against the same vectors. Deterministic: the same lexicon and text give the same proposals whatever order the terms
came in; scores are whole thousandths. Everything runs on your own machine.

```js
import { Lexicon } from "@fhr-den/symlab-shruti-nighantu";

const lexicon = new Lexicon([
  { id: "city-dhaka", text: "Dhaka" },
  { id: "part-gearbox", text: "Gearbox" },
  { id: "product-brightline", text: "Brightline Pro" },
]);
lexicon.find("আমি ঢাকা যাব, the gearbx and the bright line pro");
// [
//   { span: [4, 8], heard: "ঢাকা", termId: "city-dhaka", scorePermille: 900, kind: "transliterated", ... },
//   { span: [18, 24], heard: "gearbx", termId: "part-gearbox", scorePermille: 758, kind: "edit", distance: 1, ... },
//   { span: [33, 48], heard: "bright line pro", termId: "product-brightline", scorePermille: 950, kind: "folded", ... },
// ]
```

Spans count characters (code points) of the text as given, so `heard` is always `[...text].slice(...span)`.

## Layers and scores (permille)

- **exact** (1000): the words as written are the term's.
- **folded** (950): equal once case, Latin diacritics, apostrophes, Bengali digits and spellings, and spacing are
  folded ("DHAKA", "Dhākä", "gear box").
- **edit** (900 − ⌊1000·d / L⌋): `d` edits apart (substitution, insertion, deletion, adjacent transposition) over
  units, a letter with its Bengali signs; none below 4 units, 1 for 4–6, 2 from 7.
- **phonetic** (450 + 50 per letter of the key, up to 6): the same sound key, a consonant skeleton (`soundKey("Dhaka")`
  is `"DK"`), both in the same script.
- **transliterated**: the same sound key, one side in Bengali letters and the other in Latin (`transliterate("ঢাকা")`
  is `"dhaka"`); 900 less the edits of the Latin spellings within the threshold, else as phonetic.

A term of `k` words is compared with runs of `k − 1` to `k + 1` words. Overlapping spans are settled by score, then
the longer span, then the earlier one; each proposal keeps the next candidates for the same span in `others`.

Settings (all optional): `minScorePermille` (600), `maxProposals` (32), `maxOthers` (3),
`layers: { exact, folded, edit, phonetic, transliterated }` (all on) and `priorBandPermille` (0).

## Numbers, units and patterns

Numbers (ASCII or Bengali digits, one decimal part: `2.5`, `৫০০`), patterns of counts (`1+0+1`) and the units right
after a number (`500 mg`, `500mg`, `৫০০ মি.গ্রা.`, `৩টা`; the table is `DEFAULT_UNITS`, and
`new Lexicon(terms, { units: ["rev"] })` adds more) are never matched loosely: `turbin-7` finds `Turbine-7`,
`turbine 8` finds nothing. The ones right after a proposal (or, when none, right before it) come with it:

```js
lexicon.find("turbine-7 500 mg")[0].attached;
// [{ span: [10, 13], text: "500", kind: "number" }, { span: [14, 16], text: "mg", kind: "unit" }]
```

## Priors

A term's `prior` (a whole number, 0 by default) ranks candidates of the same span right after the score; with
`priorBandPermille`, candidates within that band of the best score rank by prior first.

## Where it runs

Mainly on the host, over committed text. A hub may later ask about a near miss as a question (off unless turned on);
the package is ready for that: no input or output, no state between finds, bounded work.

## Limits

At most 50,000 terms, 16 aliases a term, 100 characters an id or spelling, 6 words a spelling, 10,000 words a text, 64
extra units of at most 16 characters;
past them a `NighantuError` with a `code` says which.
