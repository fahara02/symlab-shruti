# @fhr-den/symlab-shruti-browser

One [Symlab Shruti](https://github.com/fahara02/symlab-shruti) dictation shared by every tab and window of a browser
profile. A shared worker holds each dictation's session with the hub. Exactly one tab speaks into a dictation, and one
dictation has the device's microphone at a time. No tab is ever left silently doing nothing: each one is told its state
and why.

Not certified, not a medical device, no claim of compliance with any standard.

- **One speaker, one microphone.** A second tab that asks to speak is refused (`speakerElsewhere`, or `micElsewhere`
  when another dictation has the microphone). `takeOver` ("use it here") moves the speaker and the microphone
  cleanly. The old tab is told `replaced`; a dictation that loses the microphone pauses at its exact sample.
- **A tab that closes or crashes** loses its Web Lock. The dictation pauses at the last sample it got, and every other
  tab sees `speakerGone` and may take over.
- **The page never touches live sound.** The speaking tab hands [Ison](https://github.com/fahara02/symlab-ison)'s
  `sink` port to the worker, which cuts, keeps and sends the sound.
- **Sound is kept on the device** until the hub has finished each part. It is sealed with AES-GCM under the signed-in
  person's key, and bounded by bytes and by age. After a reload, a lost network or a hub restart, it is sent again with
  the same part numbers. Every dropped row is reported (`gone`, `refused`, `revoked`, `age`, `room`, `purged`,
  `ownerPurged`), and another person's rows can never be read, sent or purged.
- **The cut** follows a fixed policy: shortest part, breath, long pause, soft and hard longest. The detector is
  whole-number arithmetic, ported from the `shruti-cut` crate and checked against its vectors.
- **Tokens** come from your `getToken(dictationId)`, asked again before every connection.

```js
import { openShrutiBrowser, micReadiness } from "@fhr-den/symlab-shruti-browser";
import { startCapture } from "@fhr-den/symlab-ison";

const shruti = await openShrutiBrowser({
  url: "https://hub.example",
  getToken: async (dictationId) => fetchTokenFromYourServer(dictationId), // { token, expiresInMs }
  journal: { owner: signedInPerson, key: () => yourPerPersonAesKey(), bytesMax: 200e6, ageMaxMs: 7 * 86400e3 },
  cutting: { minPartMs: 4000, breathMs: 650, longPauseMs: 1000, softMaxMs: 6500, hardMaxMs: 8000 },
  onDropped: (dropped) => log(dropped), // never content
});

const dictation = await shruti.attach(dictationIdFromYourServer, "speaker");
dictation.onState((state) => render(state)); // speaking, paused, speakerElsewhere, micElsewhere, speakerGone, …
dictation.onMessage((message) => apply(message)); // hub events, live words, readiness

const { port1, port2 } = new MessageChannel();
const capture = await startCapture(track, { sink: port1 });
await dictation.speak(port2); // or takeOver(port2) for "use it here"
```

- The worker is `@fhr-den/symlab-shruti-browser/worker.js`. Serve it with a bundler that resolves its imports, and
  pass `workerUrl` if it does not sit beside the package.
- `decodeToPcm16(file)` decodes a recording on the page (workers cannot decode m4a or mp4). `dictation.feed(pcm)`
  then sends it exactly like live sound.
- `stats()` gives counters only, never sound or text: parts sent, kept, resent and dropped, bytes kept, reconnects.

This is a test build (`next`). Its types are in `index.d.ts`. The worker's logic is tested in Node, against a real hub
too; the browser's own pieces (SharedWorker, Web Locks, IndexedDB) are thin adapters around it.
