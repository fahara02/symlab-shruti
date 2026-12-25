# @fhr-den/symlab-shruti

The dictation state machine of [Symlab Shruti](https://github.com/fahara02/symlab-shruti) as WebAssembly, for
browsers and Node 22 or newer. Commands go in, each with its moment; numbered events and wishes come out (hear this
part, read the live words, place the words). Your code does the wishes (a recogniser, a placer) and answers them.
JSON in, JSON out; sound as `Int16Array`. No runtime dependencies.

**Not certified, not a medical device, no claim of compliance with any standard.** Version 0.x: the interface may
still change.

```js
import { Dictation, checkSettings } from "@fhr-den/symlab-shruti";

const now = () => Math.floor(performance.now()); // milliseconds, whole
// Yours to supply: sound from your microphone, and a recogniser. Here, a second of quiet and a stand-in.
const pcmFrame = new Int16Array(16000); // mono 16-bit at 16 kHz
const recognise = async (pcm, sampleRate) => "no water seen";

const settings = {
  language: "en",
  languages: [{ code: "en", scripts: ["latin"] }],
  recognisers: [{ name: "local" }],
  layout: { fields: [{ id: "notes" }] },
};
console.assert(checkSettings(settings).length === 0);

const { dictation } = Dictation.start(settings, now());
dictation.sound(now(), 0, 0, 0, pcmFrame);                 // Int16Array, mono 16-bit
const step = dictation.step(now(), { kind: "cut", part: 0, partStart: 0, length: 16000 });
for (const wish of step.wishes) {
  if (wish.kind === "hear") {
    const text = await recognise(dictation.wishSound(wish.id), wish.sampleRate);
    dictation.step(now(), { kind: "result", wish: wish.id, answer: { kind: "heard", text } });
  }
}
// A "place" wish is answered with spans of the words in dictation.board().reading.
dictation.free();
```

## Placing by rules

A `place` wish can be answered by the rules of the
[`shruti-place`](https://crates.io/crates/shruti-place) crate, with the same result as the crate: a sentence that is
nothing but a field's title (or another name of it) is an instruction and makes that field the current one; otherwise
a sentence goes to the field whose terms it holds most, else to the cursor's field to confirm, else "not placed".

```js
import { Dictation } from "@fhr-den/symlab-shruti";

const settings = {
  language: "en",
  languages: [{ code: "en", scripts: ["latin"] }],
  recognisers: [{ name: "local" }],
  layout: { fields: [{ id: "windows" }, { id: "pumps" }] },
  liveWords: false,
};
// The fields in page order: their titles, other names and terms.
const fields = {
  fields: [
    { id: "windows", title: "Windows", terms: ["glass", "frame"] },
    { id: "pumps", title: "Pumps", otherNames: ["the pumps"], terms: ["flow", "valve"] },
  ],
};

const { dictation } = Dictation.start(settings, 0);
dictation.sound(1000, 0, 0, 0, new Int16Array(16000).fill(1));
const cut = dictation.step(1000, { kind: "cut", part: 0, partStart: 0, length: 16000 });
const hear = cut.wishes.find((wish) => wish.kind === "hear");
const text = "Windows. two are cracked. Pumps: the flow is low.";
const heard = dictation.step(1300, { kind: "result", wish: hear.id, answer: { kind: "heard", text } });

const place = heard.wishes.find((wish) => wish.kind === "place");
const answer = dictation.placeByRules(place, fields);
dictation.step(1600, { kind: "result", wish: place.id, answer });
console.log(dictation.board().items.map((item) => `${item.place.field ?? item.place.kind}: ${item.text}`));
// [ "instruction: Windows.", "windows: two are cracked.", "instruction: Pumps:", "pumps: the flow is low." ]
dictation.free();
```

A field id the layout does not have, a group's own id, a field described twice or a title or term of more than six
words throws an `Error` that names each one.

| Call | Returns |
|---|---|
| `checkSettings(settings)` | the problems of a settings draft, `[]` when valid |
| `Dictation.start(settings, nowMs)` | `{ dictation, step }` |
| `dictation.step(nowMs, command)` | the step the command caused |
| `dictation.sound(nowMs, part, partStart, offset, pcm)` | the same as a `sound` command, without JSON |
| `dictation.wishSound(id)` | the sound of an awaited `hear` or `readLive` wish |
| `dictation.board()` | items, open questions, every live word in spoken order, the focus |
| `dictation.events(afterSeq)` | the numbered events after `afterSeq` |
| `dictation.placeByRules(wish, fields)` | the rule placer's `placed` answer to a `place` wish |
| `dictation.free()` | gives the memory back |

Bad JSON throws an `Error` that names the path (`command.answer.confidence: expected a whole number from 0 to
1000`); everything the engine answers stays data in the step (`answer`, `failures`). The same commands at the same
moments give the same JSON.

Every shape is in [`docs/javascript.md`](https://github.com/fahara02/symlab-shruti/blob/main/docs/javascript.md) and
in the TypeScript declarations shipped with the package.

## Licence

MIT.
