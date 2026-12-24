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

| Call | Returns |
|---|---|
| `checkSettings(settings)` | the problems of a settings draft, `[]` when valid |
| `Dictation.start(settings, nowMs)` | `{ dictation, step }` |
| `dictation.step(nowMs, command)` | the step the command caused |
| `dictation.sound(nowMs, part, partStart, offset, pcm)` | the same as a `sound` command, without JSON |
| `dictation.wishSound(id)` | the sound of an awaited `hear` or `readLive` wish |
| `dictation.board()` | items, open questions, every live word in spoken order, the focus |
| `dictation.events(afterSeq)` | the numbered events after `afterSeq` |
| `dictation.free()` | gives the memory back |

Bad JSON throws an `Error` that names the path (`command.answer.confidence: expected a whole number from 0 to
1000`); everything the engine answers stays data in the step (`answer`, `failures`). The same commands at the same
moments give the same JSON.

Every shape is in [`docs/javascript.md`](https://github.com/fahara02/symlab-shruti/blob/main/docs/javascript.md) and
in the TypeScript declarations shipped with the package.

## Licence

MIT.
