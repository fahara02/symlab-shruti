# JavaScript: `@fhr-den/symlab-shruti`

The dictation of `shruti-core` as WebAssembly, for browsers and Node 22 or newer. JSON in, JSON out; sound as
`Int16Array`. The package has no runtime dependency. The Rust side is `crates/shruti-wasm`; the package folder is
`npm/shruti`, with hand-written TypeScript declarations in `npm/shruti/index.d.ts` that match this page.

Not certified, not a medical device, no claim of compliance with any standard.

```js
import { Dictation, checkSettings } from "@fhr-den/symlab-shruti";

const problems = checkSettings(settings);                        // [] when valid
const { dictation, step } = Dictation.start(settings, nowMs);    // step: the first Step
const step2 = dictation.step(nowMs, command);                    // a Step
const step3 = dictation.sound(nowMs, part, partStart, offset, pcm); // fast path for frames
const sound = dictation.wishSound(wish.id);                      // Int16Array | undefined
const board = dictation.board();                                 // items, questions, reading, focus
const events = dictation.events(afterSeq);                       // numbered events after afterSeq
const answer = dictation.placeByRules(placeWish, fields);        // the rule placer's answer
dictation.free();
```

## Contents

1. [Loading](#loading)
2. [Conventions](#conventions)
3. [Functions and methods](#functions-and-methods)
4. [Errors](#errors)
5. [Settings](#settings)
6. [Shapes used both ways](#shapes-used-both-ways)
7. [Commands](#commands)
8. [Steps](#steps)
9. [Events](#events)
10. [The board](#the-board)
11. [A whole dictation](#a-whole-dictation)
12. [Placing by rules](#placing-by-rules)
13. [Native addon for Node.js](#native-addon-for-nodejs)
14. [Building and testing](#building-and-testing)

## Loading

Importing the package loads the WebAssembly module once, with a top-level `await`: in Node from the `.wasm` file's
bytes (`initSync`), in a browser with `fetch` from the URL next to `index.js`. Nothing else needs to be called first.
A bundler must copy `pkg/shruti_wasm_bg.wasm` next to the code, as it does for any `new URL(…, import.meta.url)`.

## Conventions

- **Keys** are camelCase: `partStart`, `nextDeadline`, `ownerRevision`.
- **Enums.** An enum whose variants carry data is an object with a `kind` tag in camelCase, its data beside it:
  `{ kind: "cut", part: 0, partStart: 0, length: 16000 }`. An enum whose variants carry nothing is a string:
  `"certain"`, `"toConfirm"`.
- **A struct inside an event** stands under a key of its own (`{ kind: "phrase", phrase: { … } }`), so that its keys
  never collide with `kind`, `seq` or `at`. Wishes and commands carry their fields beside `kind`.
- **Numbers** are whole numbers from 0 to `Number.MAX_SAFE_INTEGER` (2^53 − 1). A larger or negative one, or a
  fraction, is refused on the way in. Units are as in Rust: moments and durations in milliseconds, sound in samples,
  confidence and shares in thousandths (0 to 1000). The one exception is a `hear` wish's `requestKey`, a 64-bit
  number that comes as decimal text.
- **Absent values** are `null` on the way out. On the way in a key that may be absent may be left out or be `null`.
- **Unknown keys are refused** on the way in, so a misspelt key is reported, not ignored.
- **Sound** is never inside JSON on the way out. A `hear` or `readLive` wish says how many `samples` it has; its sound
  comes from `dictation.wishSound(id)`.
- **Text** is the text that was heard or typed, as a string. It is private: do not log it.
- **Order.** The same commands at the same moments give the same JSON text, byte for byte. Object keys come out in
  alphabetical order.

Settings and commands may be given as objects or as JSON text. Every result is a plain object.

## Functions and methods

| Call | Returns | What it does |
|---|---|---|
| `checkSettings(settings)` | `SettingsProblem[]` | Checks a settings draft; `[]` when valid. |
| `Dictation.start(settings, nowMs)` | `{ dictation, step }` | Starts a dictation at `nowMs`; `step` holds the `started` event. |
| `dictation.step(nowMs, command)` | `Step` | Takes one command. |
| `dictation.sound(nowMs, part, partStart, offset, pcm)` | `Step` | The same as a `sound` command, without JSON: `pcm` is an `Int16Array`. |
| `dictation.wishSound(id)` | `Int16Array \| undefined` | The sound of an awaited `hear` or `readLive` wish. It is kept until the wish is answered (answer `taken` or `alreadyHad`), forgotten (a `forget` wish) or the dictation is finished; then `undefined`. |
| `dictation.checkField(field)` | `SettingsProblem[]` | The problems an `addField` command would meet with this field, as `checkSettings` gives them; `[]` when it would be added. Changes nothing; throws when the value is not a field at all. |
| `dictation.board()` | `Board` | Items, open questions, every live word in spoken order, the words left out, and the focus. |
| `dictation.boardChanges(sinceSeq)` | `BoardChanges` | Only what changed on the board after event `sinceSeq` (see [Board changes](#board-changes)). |
| `new BoardView()` | `BoardView` | A board kept up to date from `boardChanges`: `view.update(dictation)`, then `view.board()`. |
| `dictation.events(afterSeq = 0)` | `Event[]` | The events numbered after `afterSeq`, to send again after a lost connection. |
| `dictation.placeByRules(wish, description)` | `RulePlacedAnswer` | Answers a `place` wish by the rules of `shruti-place`, from this dictation's board: the same answer as the crate's (see [Placing by rules](#placing-by-rules)). Changes nothing; send the answer in a `result` command. |
| `dictation.readiness()` | `Readiness` | What still stands between the dictation and its signature (see [Ready to sign](#ready-to-sign)). Changes nothing. |
| `dictation.history()` | `HistoryEntry[]` | The events read as a history a person can follow (see [History](#history)). |
| `dictation.free()` | | Gives the memory back. A later call throws; a second `free()` does nothing. |

`nowMs`, `partStart`, `offset`, `afterSeq` and `sinceSeq` may be numbers or `BigInt`s. `part` is a number from 0 to 4294967295.

## Errors

Two kinds of trouble, kept apart:

- **The host's JSON does not fit** (not JSON, a wrong type, a missing or unknown key, a number out of range, an
  unknown `kind`): the call throws an `Error` whose message names the path and the problem, such as
  `command.answer.confidence: expected a whole number from 0 to 1000` or
  `settings: unknown key "langauge"; known keys: …`.
- **Settings with problems**: `checkSettings` returns them as data. `Dictation.start` throws an `Error` whose
  `message` lists their messages and whose `problems` holds them as `checkSettings` gives them.
- **Everything the core answers stays data**: a refused command is `step.answer = { kind: "refused", why }`, a failed
  recogniser is in `step.failures`. Nothing the core says is thrown.

## Settings

A `SettingsDraft`. Every key but `language`, `languages` and `recognisers` may be left out for its default.

| Key | Type | Default | Meaning |
|---|---|---|---|
| `sampleRateHz` | number | 16000 | Samples per second of mono 16-bit sound. |
| `keepsSound` | boolean | false | The client keeps its sound and sends missing ranges again when asked. |
| `language` | string | | The code of the language the dictation starts in. |
| `languages` | `LanguageDraft[]` | | The languages. |
| `recognisers` | `RecogniserDraft[]` | | Recognisers in order of preference. |
| `layout` | `{ fields: FieldDraft[] }` | no fields | The fields words can be placed in. |
| `limits` | `LimitsDraft` | every default | Limits; each one left out keeps its default. |
| `secondHearing` | boolean | false | Each part is heard a second time by another recogniser. |
| `liveWords` | boolean | true | Live words are read while a part is spoken. |
| `placement` | boolean | true | Placements are asked for after phrases and changes. |
| `lowConfidencePermille` | number | core default | Confidence below which a phrase is low. |
| `thirdHearing` | boolean | false | Two hearings that differ in a decisive word are put to a third recogniser of the language, within the part's budget, before the person is asked; the question then names the option two of three agree on. |
| `switchLanguageByScript` | boolean | false | An answer refused for its script whose letters fit another language has the part heard again in that language, once per part. |

`LanguageDraft`: `{ code, scripts, words?, decisive?, digitsAreDecisive?, foreignSharePermille?, phantoms?,
numberWords?, numberJoiners?, units?, decimalPoints?, commands?, patterns?, equivalents?, trailingCommands?,
digitZero?, undoLastSentence?, nearHeadingPermille? }`. `scripts` holds names from `"latin"`, `"bengali"`, `"devanagari"`, `"arabic"`, `"cyrillic"`,
`"greek"`, `"han"`, `"other"`. `digitsAreDecisive` is `true` and `foreignSharePermille` the core's default when left
out. `phantoms` are phrases recognisers write over silence; `numberWords` (`[{ word: "eighteen", value: 18 }]`),
`numberJoiners` (`["and"]`) and `units` (`[{ word: "millimetres", written: "mm" }]`) serve the `number` and `unit`
rules, with `decimalPoints` (`["point"]`) starting the decimal part of a number; `commands`
(`[{ phrase: "scratch that", command: "undoLast" }, { phrase: "next row", command: "nextRow" }]`) are phrases that
are commands when said on their own, several phrases per command allowed: also `"newLine"`, `"newParagraph"`,
`"fullStop"` (text commands, written in the item as a form), `"stopDictation"`, `"nextField"`, `"previousField"`;
`patterns` are commands with heard words in them, `{ command, prefix, middle? }`:
`{ command: "correctLast", prefix: "no" }` ("no, left": the last decisive word of the phrase before becomes the heard
decisive word), `{ command: "change", prefix: "change", middle: "to" }` ("change left to right": the last
occurrence of the heard words in the recent phrases) and `{ command: "goTo", prefix: "go to" }` ("go to comments":
the field of that spoken name). A phrase is a command only when all of it fits; a command that cannot act stays words;
`equivalents` are groups of words that mean the same (`[["18", "eighteen"]]`); `trailingCommands` (`["undoLast"]`)
lets a fixed command also act at the end of a phrase, when it is a sentence of its own or stands after a pause in the
word times ("Twelve millimetres. Scratch that."); `digitZero` (`"০"`) writes every digit of a phrase, and of the
`number` rule, in that script.
`nearHeadingPermille` (0 to 500,
default 300; 0 never asks) is how far a phrase said alone may be from a field's spoken name in this language (the
field's `names`) and still be asked about as that heading misheard: a question of kind `"nearHeading"` whose option
1 is the name, never a silent guess. It is counted in letter edits per thousand letters of the longer of the two. A
phrase with a decisive word the name lacks ("no", "left"), a name inside a longer sentence, and the exact name are
never asked about; a second hearing that wrote the name exactly settles it with no question.

`RecogniserDraft`: `{ name, languages?, answerBudgetMs?, fallback?, shortestMs? }`. `languages` empty or left out: all.
`shortestMs` (0 to 10 000, default 0: none) is the shortest part the recogniser is sent: a shorter part goes to the
next recogniser that takes it, and when none does, it is not heard (see `cut` and `notHeard`).

`FieldDraft`: `{ id, fields?, holdsAlone?, words?, names? }`. A field with `fields` is a group whose fields repeat in
rows. `words` go with every hearing while the cursor stands in the field (those written in the part's language's
scripts, within the word list's limit); `names` (`[{ language: "en", name: "comments" }]`) are what the person calls
the field, for "go to <name>".

`LimitsDraft` keys (all numbers): `keptSoundMsMax`, `partMsMax`, `partBudgetMs`, `partWaitMs`, `liveFirstMs`,
`liveEveryMs`, `liveBudgetMs`, `placeBudgetMs`, `openPartsMax`, `parallelHearingsMax`, `partsMax`, `answerCharsMax`,
`wordsPerSecondMax`, `wordsExtraMax`, `partWordsMax`, `repeatsMax`, `itemsMax`, `itemSpansMax`, `questionsMax`,
`eventsMax`, `partGapsMax`, `soundBlockMs`. Their defaults and ranges are in
`crates/shruti-core/src/model/defaults.rs`.

### Problems

`checkSettings` returns every problem at once. Each has `kind`, its data and a readable `message`. Names, rules and
`what` are the core's own words (`"sample_rate_hz"`, `"a recogniser"`); positions count as the core counts them.

| `kind` | Data |
|---|---|
| `outOfRange` | `name`, `value` |
| `inconsistent` | `rule` |
| `tooMany` | `what`, `max` |
| `badName` | `what` |
| `duplicate` | `what`, `position` |
| `unknown` | `what`, `position` |
| `missing` | `what` |
| `tooDeep` | `position` |

## Shapes used both ways

| Type | JSON |
|---|---|
| `WishId` | `{ epoch, number }` |
| `Source` | `{ kind: "part", part }` or `{ kind: "amendment", amendment }` |
| `WordRange` | `{ start, end }`: words from `start` up to, not including, `end` |
| `Span` | `{ source, words }` |
| `Place` | `{ kind: "field", field, row }`, `{ kind: "notPlaced" }`, or `{ kind: "instruction" }` for words said to steer the dictation, such as a spoken heading. `row` is 0 for a plain field, from 1 in a group's field; it may be left out on the way in (0). |
| `Certainty` | `"certain"` or `"toConfirm"` |
| `Rule` | `"number"` (spoken numbers as digits), `"unit"` (a unit word as the language writes it), `"newLine"`, `"newParagraph"` or `"fullStop"` (the words of a text command, written as `"\n"`, `"\n\n"` or `"."` joined to the word before) |
| `Reply` | `{ kind: "choose", option }`, `{ kind: "typed", text }` or `{ kind: "dismiss" }`. Option 0 keeps the words as first heard. |
| `Focus` | `{ field, row, only }`; `field` is `null` when there is no cursor |

## Commands

| `kind` | Other keys | Meaning |
|---|---|---|
| `sound` | `part`, `partStart`, `offset`, `pcm` (array of samples −32768 to 32767) | Sound of a part. Prefer `dictation.sound`. |
| `cut` | `part`, `partStart`, `length`, `voiced?` | The part is complete with `length` samples. `voiced` (default `true`, the safe side) says whether the host's speech detector heard a voice in it: a part too short for every recogniser, or answered with empty text, is then not heard (`tooShort`, `emptyAnswer`) and must be looked at; with `voiced: false` it is silence: it is heard with no word list and ends as `notHeard` with the reason `unvoiced` (no phrase, nothing to look at). A short "no" can decide a meaning, so leave `voiced` out when unsure. Written back only when `false`. |
| `discard` | `part` | The part was no speech. |
| `pause` | | Sound is refused until `unpause`. |
| `unpause` | | |
| `language` | `code` | Parts not yet seen are heard in this language. |
| `focus` | `field?`, `row?`, `only?` | The person's cursor moved; left out: no field, row 0, not only. |
| `undo` | `part?` | Takes a phrase out; left out or `null`: the last one. |
| `answer` | `question`, `reply` | The person's reply to a question. |
| `edited` | `items` (item ids) | The person changed these items: they are the person's now. |
| `lateText` | `part`, `text` | The text of a part that ended not heard or missing, come later (heard again, or typed for it). A spoken change waiting on the part is carried out on it. Once per part; refused for any other part. |
| `stop` | `nextPart` | The dictation ends once parts before `nextPart` are done. |
| `tick` | | Time passed; send one at `step.nextDeadline`. |
| `result` | `wish`, `answer` | The answer to a wish. |
| `placeAgain` | | Asks for a new `place` wish although nothing new was heard, for instance after the person moved an item to another field in the page. With a placement under way, the new wish follows once that one is answered; asked twice meanwhile, still one wish. A `placeAsked` event records it. With `placement: false` in the settings it is `ignored` with `why: "placementOff"`. |
| `addField` | `field`: a field as in `layout.fields` (`{ id, fields?, holdsAlone?, words?, names? }`) | Adds the field, or a group with its fields, at the end of the layout for the rest of the dictation, without a new start. It is checked as the settings are, with the fields already there: a field the check refuses is `refused` with `badField` and changes nothing; `dictation.checkField(field)` lists its problems. Items keep their places, a `fieldAdded` event records the field (a rebuild has it too), and a `place` wish follows. Fields are only added: none is removed or renamed. Written back with every key. |

### Answers to wishes

| `kind` | Other keys | Answers |
|---|---|---|
| `heard` | `text`, `confidence?` (0 to 1000 or `null`), `provisional?` (default `false`) | `hear`. Empty text (or only spaces) means the recogniser heard nothing: the part ends at once and no other recogniser is asked. `provisional: true` shows the words "to confirm", as a fallback's are; written back only when `true`. |
| `heardTimed` | `text`, `confidence?`, `times`: `[{ startMs, endMs }]`, one per word, from the start of the part's sound, `provisional?` | `hear` |
| `live` | `text` | `readLive` |
| `placed` | `items`: `[{ keep?, place, certainty?, spans }]`, `forms?`: `[{ item, rule, span }]` | `place`. `keep` is an engine's item id to keep, or left out for a new one; `certainty` defaults to `"certain"`. Spans, never text: the core builds the text. A form asks for a rule over `span`, inside the item at position `item` of `items`; the core computes what it writes. |
| `failed` | `why`: `"error"`, `"refused"` or `"unavailable"` | any |

```js
{ kind: "result", wish: { epoch: 0, number: 3 }, answer: { kind: "heard", text: "…", confidence: 870 } }
```

## Steps

```ts
{ answer, events, wishes, live, notes, failures, nextDeadline }
```

`nextDeadline` is the moment to send a `tick`, or `null`.

### `answer`

| `kind` | Other keys |
|---|---|
| `taken` | |
| `alreadyHad` | |
| `ignored` | `why`: `"unknownWish"`, `"lateAnswer"`, `"wrongKind"` or `"placementOff"` (`placeAgain` with placement off) |
| `refused` | `why`: `{ kind }` with `kind` one of `finished`, `stopping`, `paused`, `gap` (and `expected`), `pastCut`, `overLimit` (and `limit`), `conflict` (and `rule`), `unknownPart`, `unknownQuestion`, `unknownLanguage`, `unknownField`, `nothingToUndo`, `badField` (`addField` with a field the check refuses) |
| `fault` | `rule`: the internal rule that broke; the dictation answers every later command with it |

### `wishes`

| `kind` | Keys |
|---|---|
| `hear` | `id`, `part`, `recogniser` (its position in the settings), `language`, `words` (the language's word list), `sampleRate`, `samples`, `until`, `second`, `requestKey` |
| `readLive` | `id`, `part`, `language`, `sampleRate`, `samples`, `until` |
| `place` | `id`, `ownerRevision`, `until`, `refused` (why the last placement was refused, or `null`) |
| `forget` | `id`: the core no longer waits for this wish |

`until` is the moment after which the answer is no longer waited for. The sound of `hear` and `readLive` is
`dictation.wishSound(id)`. A `place` wish is answered from `dictation.board()`. `requestKey` is the same for the
same part, recogniser, language and sound, also after a rebuild, for providers that take a key for repeated requests;
it is a 64-bit number and so comes as decimal text, the one number that is not a JSON number.

### `live`, `notes`, `failures`

- `live`: `[{ part, settled, moving }]`: live words of an open part.
- `notes`: `{ kind: "cutByEngine", part, length }` or `{ kind: "sendAgainFrom", part, offset }`.
- `failures` (`kind` and keys):

| `kind` | Keys |
|---|---|
| `hearingFailed` | `part`, `recogniser`, `why` (as in a `failed` answer) |
| `answerRefused` | `part`, `recogniser`, `why`: `"tooLong"`, `"tooManyWords"`, `"foreignScript"`, `"controlCharacters"`, `"badTimes"`, `"phantom"` or `"repeats"` |
| `hearingTimedOut` | `part`, `recogniser` |
| `liveFailed` | `part` |
| `placementRefused` | `why`: a placement fault |
| `placementFailed` | `wish` |
| `wordsNotCovered` | `count` |

A placement fault is one of `"stale"`, `"unknownField"`, `"badRow"`, `"emptySpan"`, `"spanOutOfRange"`,
`"sourceGone"`, `"wordTwice"`, `"splitsDecisive"`, `"personsWords"`, `"unknownItem"`, `"personsItem"`,
`"keptTwice"`, `"tooMany"`, `"formOutsideItem"`, `"ruleDoesNotApply"`.

## Events

Every event is `{ seq, at, kind, … }`: its number from 1 without holes, its moment, its kind and what it carries.

| `kind` | Other keys |
|---|---|
| `started` | `settings`: `{ sampleRateHz, keepsSound, language, recognisers: [{ name, languages, answerBudgetMs, fallback, shortestMs }], fieldCount, limits, secondHearing, liveWords, placement, lowConfidencePermille, thirdHearing, switchLanguageByScript }` |
| `rebuilt` | `epoch` |
| `phrase` | `phrase`: `{ part, start, length, text, language, recogniser, confidence, doubt, gaps, times }` |
| `notHeard` | `notHeard`: `{ part, start, length, reason, gaps }`; `reason` is `"noRecogniser"`, `"allFailed"`, `"tooManyGaps"`, `"tooShort"` (a voice was heard but the part was shorter than every recogniser takes) , `"emptyAnswer"` (a voice was heard but the recogniser answered with no text) or `"unvoiced"` (silence: the cut said no voice was heard, and no words came); `tooShort` and `emptyAnswer` mean something was said here that nobody understood, and the part is listed in `readiness().notHeard`; an `unvoiced` part is not (it only accounts for its samples) |
| `discarded` | `part` |
| `missing` | `missing`: `{ part, last, from, to }`: parts `part` to `last` never arrived; `to` is `null` when the end is not known |
| `languageSet` | `from` (a part), `code` |
| `focusSet` | `focus` |
| `paused` | |
| `unpaused` | |
| `undone` | `part`, `kept` (the person's item ids that stay) |
| `edited` | `items` |
| `placed` | `placement`: `{ revision, changes }` |
| `asked` | `question` |
| `answered` | `question` (its id), `reply` |
| `stopping` | `nextPart` |
| `leftNotPlaced` | `why`: a placement fault |
| `spoken` | `part`, `command`: a phrase was a spoken command (`"undoLast"`, `"correctLast"`, `"change"`, `"nextRow"`, `"goTo"`, `"nextField"`, `"previousField"`, `"stopDictation"`); what it does follows in the same step, and the command's own phrase is taken out (`undone`). On `"stopDictation"` the host stops the dictation. Text commands (`"newLine"`, `"newParagraph"`, `"fullStop"`) make no event: their words are placed and the item's `forms` show the mark |
| `corrected` | `target`, `with` (spans): the heard words `with`, said in the command's phrase, stand in for the words `target`, which are replaced |
| `notCarriedOut` | `change`: `{ part, command, reason, waitsFor }`, a spoken change not carried out; its phrase stays as words. `reason.kind` is `"targetUnknown"` (`missingPart`: it waits on that part not heard), `"noTarget"`, `"severalTargets"`, `"alreadyThatValue"`, `"hiddenInLongerWord"` (`word`), `"belongsToPerson"` (`item`, `null` for typed text) or `"waitsOnQuestion"` (`question`); `waitsFor` is the part it waits on, or `null` |
| `lateText` | `part`, `text`: the text of a part not heard came later; its words are the part's phrase now |
| `placeAsked` | the host asked for a new placement (`placeAgain`) |
| `fieldAdded` | `field`: `{ id, fields, holdsAlone, words, names }`, every key written: the field added at the end of the layout (`addField`) |
| `finished` | `phrases`, `revision` |

- `doubt`: `{ provisional, lowConfidence, unchecked, disputed, unasked }`, all booleans.
- `gaps`: `[{ from, to }]` on the dictation's sound clock. `times`: where each word was said, `[{ from, to }]` on
  the same clock, one per word; empty when the recogniser gave no word times.
- A change: `{ kind: "added", item }`, `{ kind: "replaced", item }` or `{ kind: "removed", id }`.
- An item: `{ id, owner, place, certainty, spans, text, disputes, forms }`; `owner` is `"engine"` or `"person"`,
  `disputes` the ids of the questions about its words, `forms` the words written by a rule:
  `[{ rule, span, written }]`, with `text` holding what the rule wrote.
- A question: `{ id, kind, part, words, text, options, recommended }`, the same keys for every kind; `kind` is
  `"heardDifferently"`, `"heardOnce"` or `"nearHeading"`, `text` the words to show (option 0), `options` the texts to
  choose from, `recommended` the option two of three hearings agree on (a
  third hearing was asked and agreed with one of them), or `null`. It is a hint: nothing is settled without the
  person's reply. A `"nearHeading"` question holds every word of a phrase said alone that is close to a field's
  spoken name, such as `{ "id": 0, "kind": "nearHeading", "part": 2, "words": { "start": 0, "end": 1 }, "options":
  ["Sommery.", "summary"], "text": "Sommery.", "recommended": null }`; option 1 is the name in normal form. While it is open, every
  item holding words said after it names it in `disputes` and is shown to confirm; choosing 1 makes the name the
  phrase's words, and the next placement places everything again.
- **Show every question.** A page may ignore an event or wish kind it does not know, never a question: every question
  kind carries the same fields (`QuestionBase` in `index.d.ts`), so show an unknown kind by its `text` and `options`
  and send the reply as for any other.

The `started` event shows what the core's checked settings let be read: their languages and fields cannot be listed
from them, so they are what was given to `Dictation.start`.

## The board

```ts
{ items: Item[], questions: Question[], reading: [{ source, word, text }], leftOut: Item[], focus: Focus,
  spokenOrder: number[], changesNotMade: UnmadeChange[], changedReadings: [{ source, now, was }] }
```

- `items`: every item, by id.
- `spokenOrder`: the ids of `items` in spoken order, by the first word of each. Show the items of a field in this
  order: words chosen in a late answer stand where they were said, and the next item stands after an item the person
  typed on (see "Text the person typed" in the guide).
- `questions`: the open questions, by id.
- `reading`: every live word, phrase by phrase in spoken order, with the words chosen in answer to a question standing
  where the words they replaced stood. Each word has its source and position, so a placer answers a `place` wish with
  spans of them: `{ source: word.source, words: { start: word.word, end: word.word + 1 } }`, joined into longer spans
  where they follow each other.
- `leftOut`: the "not placed" items the core makes for every run of words that no item or question holds, with ids
  from the next free one: what a placement would leave out. They are not on the board until a placement is taken.
- `focus`: the person's cursor.
- `changesNotMade`: the spoken changes not carried out, by part, `{ part, command, reason, waitsFor }` as in the
  `notCarriedOut` event. Tell the person why ("no, right" was not carried out: part 1 was not heard); their words stay
  and may be placed. A change waiting on a part not heard (`waitsFor`) is carried out when a `lateText` command gives
  that part's text, and leaves the list; so does a change whose phrase is undone.
- `changedReadings`: what each carried-out spoken change of a decisive word reads now and read before. Show both,
  "right (was left)": the items holding the new words are shown to confirm.

`board()` writes the whole board each time: about 0.7 KB per phrase. A page that reads it at every step pays for the
whole dictation at every step. To pay only for what changed, keep the board with `boardChanges`.

### Board changes

`dictation.boardChanges(sinceSeq)` gives what changed after event `sinceSeq`:

```ts
{ kind: "changes", since, seq, items: Item[], removed: number[], reading: [{ part, words: ReadingWord[] }],
  questions: Question[], leftOut: Item[], focus: Focus }
```

- `items`: the items added or changed, as they are now. `removed`: the ids of items taken off.
- `reading`: the reading of each phrase that changed (new words, or words withdrawn or replaced), in spoken order. Its
  `words` stand in the place of that phrase's earlier words; `[]` when none is live any more.
- `questions`, `leftOut` and `focus` come whole, as in `board()`; they are small.
- `seq`: the last event included. Ask from it next time.

`boardChanges(0)` is the whole board as changes. Every event of the dictation is kept, so any event from 0 to the last
can be asked about. An event not reached yet answers `{ kind: "readWhole", seq }`, never a partial list: read `board()`
again (or start a new view) and go on from `seq`. To apply the changes yourself: put each item in by its id, take out
the removed ids, replace each phrase's reading by `part`, and join the phrases' readings in order of `part`.
`BoardView` does exactly that:

```js
import { BoardView } from "@fhr-den/symlab-shruti";
const view = new BoardView();
// after each step:
view.update(dictation);            // asks boardChanges(view.seq) and applies it
const board = view.board();        // the same as dictation.board()
```

The changes cost as much as the change. At 300 phrases, a phrase's changes are about 1 KB; the whole board is 215 KB.

### Later parts while an earlier one is still being heard

The core puts parts in the order spoken (guarantee 6). A part still being heard holds back the `phrase` events of the
parts after it, even when their answers are in. Until it is answered, fails or runs out of time, the board has no words
of the later parts. The words are not lost. To show them with the gap marked:

1. `dictation.readiness().beingHeard` lists the parts being heard, and `awaited` the run of parts awaited.
2. The page sent the `heard` answers itself, so it has the text of the later parts. Show that text after
   `board().reading`, apart from it (for example greyed out), with a gap marked for each part in `beingHeard`.
3. When the `phrase` events for those parts arrive, the core puts their words on the board in spoken order and asks for
   a new placement. Drop the shown text then.

An option that emits the later phrases at once, with the late part named before them, is designed in
[design/later-parts.md](design/later-parts.md). 1.0 does not have it.

## Ready to sign

`dictation.readiness()`:

```ts
{ ready, broken, questions, toConfirm, notPlaced, shownNotPlaced, instructions, notHeard, missing, beingHeard, awaited }
```

`questions` are open question ids; `toConfirm`, `shownNotPlaced` and `instructions` item ids; `notPlaced` runs of live
words no item or question holds, as spans; `notHeard` and `beingHeard` part numbers; `missing` runs of parts that
never arrived, `[{ first, last }]`; `awaited` the parts not written yet that the dictation still waits for,
`{ first, last }` or `null`. `ready` is true when every list is empty but `instructions` (spoken headings keep nothing
from being ready) and the dictation is not `broken`. The check changes nothing and makes no event.

## History

`dictation.history()` reads the events as a history: one `{ seq, at, kind, … }` per line, in event order, a placement
giving one line per item. Kinds: `started` (`language`), `rebuilt`, `heard` (`part`, `language`, `recogniser`, `text`,
`doubt`), `notHeard` (`part`, `reason`), `discarded`, `missing` (`first`, `last`), `languageSet`, `focusSet`,
`paused`, `unpaused`, `placed` (`item`, `place`, `text`, `certainty`, `new`), `removed` (`item`), `undone`, `edited`,
`asked` (`question`, `questionKind`, `part`, `options`, `recommended`), `answered` (`question`, `reply`), `spoken`,
`corrected` (`target`, `replaced`, `with`: both texts), `notCarriedOut` (`part`, `command`, `reason`), `lateText`
(`part`, `text`), `leftNotPlaced`, `stopping`, `finished`, `placeAsked`, `fieldAdded` (`field`: its id). It holds the
words:
it is the host's record.

## A whole dictation

```js
import { Dictation } from "@fhr-den/symlab-shruti";

const settings = {
  language: "en",
  languages: [{ code: "en", scripts: ["latin"], decisive: ["left", "right", "no"] }],
  recognisers: [{ name: "local" }],
  layout: { fields: [{ id: "notes" }] },
  liveWords: false,
};
const { dictation } = Dictation.start(settings, 0);

// One second of sound in frames, then its cut.
for (let offset = 0; offset < pcm.length; offset += 1600) {
  dictation.sound(1000, 0, 0, offset, pcm.subarray(offset, offset + 1600));
}
const cut = dictation.step(1000, { kind: "cut", part: 0, partStart: 0, length: pcm.length });

// The hear wish: give its sound to a recogniser, answer with what it heard.
const hear = cut.wishes.find((wish) => wish.kind === "hear");
const text = await recognise(dictation.wishSound(hear.id), hear.sampleRate);
const heard = dictation.step(1300, { kind: "result", wish: hear.id, answer: { kind: "heard", text } });

// The place wish: spans of the words in the reading.
const place = heard.wishes.find((wish) => wish.kind === "place");
const { reading } = dictation.board();
const words = { start: reading[0].word, end: reading[reading.length - 1].word + 1 };
dictation.step(1600, {
  kind: "result",
  wish: place.id,
  answer: { kind: "placed", items: [{
    place: { kind: "field", field: "notes", row: 0 },
    spans: [{ source: reading[0].source, words }],
  }] },
});

const stopped = dictation.step(1700, { kind: "stop", nextPart: 1 });
// stopped.events ends with { kind: "finished", … }; dictation.board().items holds the text.
dictation.free();
```

The tests in `npm/shruti/test` run this dictation, the problems of settings, and the same run twice for the same
JSON.

## Typed words, then said words

The engine does not see what a person types. When the person types into an item and then speaks, ask
`dictation.afterTyped(typed, said, code?)` what goes between them, by the language's joining rule (the
guide's "One sentence or two"):

```js
dictation.afterTyped("There is no", "broken glass in the hall.");
// { join: "one", reason: "leftCannotEnd", between: " " }
dictation.afterTyped("No broken glass", "Small crack in the left window.");
// { join: "two", reason: "rightBegins", between: ". " }
```

Write `between` between the typed and the said words. `between: null` means: put the said words in an
item of their own, shown "to confirm" when `join` is `"unsure"`; never join them silently. `code`
picks the language (the dictation's language when left out); the grammar shipped for `en`, `bn` and
`es` is used unless the settings give one.

## Placing by rules

`dictation.placeByRules(wish, description)` answers a `place` wish with the rules of `shruti_place::RulePlacer`, run
on this dictation's own board inside the WebAssembly module: for the same dictation and the same fields it returns
the same answer as the crate, byte for byte (`crates/shruti-wasm/tests/rule_placer.rs` runs both). The rules, in
order: a cursor set to "only here" takes every word; a sentence that is nothing but a field's title or other name is
an `instruction` and makes that field the current one, whose field takes the sentences after it; otherwise a sentence
goes to the field whose terms it holds most often (a tie to the field first on the page), else to the cursor's field
to confirm, else "not placed". A field in a group takes the cursor's row (at least 1). The person's words are never
placed; an engine's item that starts with the same word in the same place keeps its id.

`wish` is the `place` wish as a step gave it (or its JSON text). `description` lists the fields in page order:

```js
{ fields: [{ id: "windows", title: "Windows", otherNames: ["the glass"], terms: ["glass", "frame"] }] }
```

`title`, `otherNames` and `terms` may be left out. Headings and terms are matched word for word in normal form
(case and closing punctuation do not count). The answer is `{ kind: "placed", items, forms }`, each item
`{ keep, place, certainty, spans }`; `place` may be `{ kind: "instruction" }` for a spoken heading. It throws an
`Error` for a wish that is not a `place` wish, bad JSON or an unknown key (naming its path), and for a description
that does not fit the layout, naming every fault at once: `description: not valid: fields[0]: not a field of the
layout that takes words; fields[2]: the field is described twice`. A group's own id takes no words; describe its
fields.

## Native addon for Node.js

`@fhr-den/symlab-shruti-node` (folder `npm/shruti-node`, Rust crate `crates/shruti-node`) is the same dictation as a
native Node.js addon built with napi-rs, for Node 22 or newer, Bun, Deno and Electron's main process. It has the same
API and the same `index.d.ts` as this package, so everything on this page holds for it too and switching is one
import:

```js
import { Dictation, checkSettings } from "@fhr-den/symlab-shruti-node";
```

Both packages wrap one engine, the crate `shruti-engine-json` (a dictation driven by JSON text, with the rule
placer); `shruti-wasm` and `shruti-node` are thin edges over it with one shape, and one JavaScript file,
`npm/shruti/dictation.js`, turns either into the API. The same commands give the same JSON from both, byte for byte:
the native package's parity test drives a long dictation through both and compares every step, and the tests of
`npm/shruti` run through both packages.

Choose the WebAssembly package for browsers and wherever one portable file matters; choose the native one on a server
or desktop host where speed counts. Sound goes to the addon without a copy at the edge, where WebAssembly copies each
frame into its memory. The addon is prebuilt for linux-x64 and linux-arm64 (glibc), win32-x64, darwin-x64 and
darwin-arm64, one npm package per platform, installed as optional dependencies; elsewhere, importing it throws an
`Error` that names the platform and what it tried. `npm/shruti-node/README.md` has the details, and
`npm run bench` there compares the two.

## Building and testing

The package is built with `wasm-pack` (target `web`, release, no generated TypeScript: `index.d.ts` is written by
hand) into `npm/shruti/pkg`, which is not committed:

```sh
cd npm/shruti
npm run build      # wasm-pack build … --target web, then copies LICENSE next to the package
npm test           # node --test, Node 22 or newer
npm pack --dry-run # the files that would be published
```

The Rust mapping has unit tests of its own (`cargo test -p shruti-wasm`): every command and answer is written and read
back to the same value, and wrong JSON names its path.
