// The real hub as Maya runs it: shruti-server with the config Maya writes. Skipped without
// SHRUTI_SERVER (the binary), as the other packages' end-to-end tests are.

import { test } from "node:test";
import assert from "node:assert/strict";
import { startRealHub } from "../src/real-hub.js";
import { script } from "../src/recogniser.js";
import { seeded } from "../src/prng.js";
import { connect } from "../../shruti-client/index.js";

const binary = process.env.SHRUTI_SERVER;

// covers: REQ-MAYA-007
test("the real hub takes Maya's config, hears through the scripted recogniser, and comes back on its journal after a kill", { skip: !binary }, async () => {
  const rand = seeded(3);
  const hub = await startRealHub({ hearing: script(rand) }, { expirySeconds: 30 });
  try {
    const events = [];
    const session = await connect({ url: hub.url, transport: "ws", hello: { kind: "open", profile: "maya", role: "speaker" }, onMessage: (m) => events.push(m), onState: () => {} });
    const id = session.dictationId;
    const pcm = new Int16Array(16_000);
    for (let i = 0; i < pcm.length; i++) pcm[i] = Math.round(3000 * Math.sin(i / 8));
    await session.sound({ part: 0, partStart: 0, offset: 0, pcm });
    assert.equal((await session.send({ kind: "cut", part: 0, partStart: 0, length: pcm.length })).kind, "taken");
    for (let i = 0; i < 100 && !events.some((m) => m.event?.kind === "phrase"); i++) await new Promise((r) => setTimeout(r, 50));
    const phrase = events.find((m) => m.event?.kind === "phrase")?.event.phrase;
    assert.ok(phrase?.text, "heard through the scripted recogniser");
    assert.match(phrase.soundSha256, /^[0-9a-f]{64}$/);
    await session.close();
    await hub.kill();
    await hub.restart();
    const again = [];
    await connect({ url: hub.url, transport: "ws", hello: { kind: "attach", dictationId: id, role: "viewer", receivedSeq: 0 }, onMessage: (m) => again.push(m), onState: () => {}, reconnect: false });
    for (let i = 0; i < 40 && !again.some((m) => m.event?.kind === "phrase"); i++) await new Promise((r) => setTimeout(r, 50));
    assert.ok(again.some((m) => m.event?.kind === "phrase" && m.event.phrase.part === 0), "the phrase came back from the journal");
    assert.deepEqual(hub.crashed(), []);
  } finally {
    await hub.stop();
  }
});
