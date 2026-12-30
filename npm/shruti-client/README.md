# @fhr-den/symlab-shruti-client

A small client of a [Symlab Shruti](https://github.com/fahara02/symlab-shruti) server, for browsers and Node 22 or
newer. No dependencies. One API over three transports: WebSocket, server-sent events, or long polling over plain
HTTP. When the connection drops, it connects again with a growing pause and resumes after the last event it has, so
your `onMessage` gets every event once and in order.

Not certified, not a medical device, no claim of compliance with any standard.

```js
import { connect } from "@fhr-den/symlab-shruti-client";

const session = await connect({
  url: "http://127.0.0.1:7700",               // shruti-server --demo
  transport: "ws",                            // or "sse", "poll"
  hello: { kind: "open", profile: "inspection", role: "speaker" },
  onMessage(message) {
    if (message.kind === "event" && message.event.kind === "phrase") console.log(message.event.phrase.text);
  },
});

const pcm = new Int16Array(16000);           // one second of sound at 16 kHz
await session.sound({ part: 0, partStart: 0, offset: 0, pcm });
await session.send({ kind: "cut", part: 0, partStart: 0, length: pcm.length });
await session.send({ kind: "stop", nextPart: 1 });
await session.close();
```

- `send` and `sound` resolve with the core's answer, such as `{ kind: "taken" }`.
- A command sent again after a reconnect counts once (`alreadyHad`), so resending is safe.
- With a token: `connect({ token, … })`. On WebSocket it goes as the protocol `bearer.<token>`, since browsers cannot
  set headers there.
- A service acting for a person adds `onBehalfOf: "<person>"` to the hello (its token must be allowed to
  delegate); the client keeps it when it attaches again.
- A connection counts as up only once the server answered it (a welcome, or the stream's first response). The pause
  between attempts grows (100 ms doubling, jittered to between half and all of it) up to 1 s while `urgent()` says
  something waits to go, 5 s otherwise; it starts again from the first after a welcome or an answer, and the browser's
  `online` event connects at once. When the server no longer knows an HTTP session (404, e.g. after a
  refused resume), the client opens a fresh one that attaches after the last event; a refusal that may pass
  (`speakerPresent`, `overLimit`) is tried again, any other ends the session.

See `docs/server.md` and `docs/protocol.md` in the repository for the messages.
