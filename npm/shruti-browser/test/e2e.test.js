// End to end against a real hub: `shruti-server --demo` (scripted words, no model). The worker's
// core with the real client; SHRUTI_SERVER names the binary, and the test is skipped without it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { connect } from "../../shruti-client/index.js";
import { Coordinator } from "../src/coordinator.js";
import { Journal, MemoryStore } from "../src/journal.js";

const binary = process.env.SHRUTI_SERVER;
const POLICY = { minPartMs: 4000, breathMs: 650, longPauseMs: 1000, softMaxMs: 6500, hardMaxMs: 8000 };
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function startServer() {
  const server = spawn(binary, ["--demo", "--listen", "127.0.0.1:0"], { stdio: ["ignore", "ignore", "pipe"] });
  let text = "";
  const url = await new Promise((resolve, reject) => {
    server.stderr.on("data", (chunk) => {
      text += chunk;
      const found = text.match(/http:\/\/127\.0\.0\.1:\d+/);
      if (found) resolve(found[0]);
    });
    server.on("exit", () => reject(new Error(`the server ended: ${text}`)));
  });
  return { server, url };
}

/** A voice for `ms`, then the room for `pauseMs`, as 20 ms frames. */
function frames(port, ms, pauseMs) {
  let n = 0;
  const one = (size) => {
    const pcm = new Int16Array(320);
    for (let k = 0; k < 320; k++) pcm[k] = ((k * 7919 + n) % (size * 2 + 1)) - size;
    n += 1;
    port.onEvent({ type: "frame", pcm: pcm.buffer, samples: 320 });
  };
  for (let i = 0; i < ms / 20; i++) one(6000);
  for (let i = 0; i < pauseMs / 20; i++) one(100);
}

test("a dictation spoken through the worker core reaches a real hub, every tab sees it, and the device keeps nothing after", { skip: !binary }, async () => {
  const { server, url } = await startServer();
  try {
    const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
    const journal = new Journal(new MemoryStore(), { owner: "ann", key: async () => key, bytesMax: 50_000_000, ageMaxMs: 3_600_000 });
    const coordinator = new Coordinator({
      connect,
      url,
      transport: "ws",
      cutting: POLICY,
      detector: {},
      journal,
      micLock: async () => () => {},
      tabGone: () => new Promise(() => {}),
      consume: (port, onEvent) => {
        port.onEvent = onEvent;
        return () => {};
      },
      now: () => performance.now(),
    });
    const inbox = { a: [], b: [] };
    coordinator.addTab("a", (m) => inbox.a.push(m));
    coordinator.addTab("b", (m) => inbox.b.push(m));
    const call = async (tab, message) => {
      const req = Math.random();
      await coordinator.fromTab(tab, { ...message, req });
      const reply = inbox[tab].findLast((m) => m.t === "reply" && m.req === req);
      assert.ok(reply.ok, JSON.stringify(reply.error));
      return reply.value;
    };
    const { dictationId } = await call("a", { t: "open", profile: "inspection", role: "speaker" });
    await call("b", { t: "attach", dictationId, role: "viewer" });
    const port = {};
    await call("a", { t: "speak", dictationId, port });
    frames(port, 4_500, 1_200);
    frames(port, 2_000, 0);
    await call("a", { t: "stopSpeaking", dictationId });
    const phrases = (tab) => inbox[tab].filter((m) => m.t === "message" && m.message.kind === "event" && m.message.event.kind === "phrase").map((m) => m.message.event.phrase);
    for (let i = 0; i < 100 && phrases("b").length < 2; i++) await wait(100);
    assert.deepEqual(phrases("a").map((p) => p.part), [0, 1], "each cut part was heard");
    assert.deepEqual(phrases("b").map((p) => p.text), phrases("a").map((p) => p.text), "the viewer tab sees the same words");
    for (let i = 0; i < 50 && (await journal.kept()).length > 0; i++) await wait(100);
    assert.deepEqual(await journal.kept(), [], "the hub finished every part: the device keeps nothing");
    await call("a", { t: "leave", dictationId });
    await call("b", { t: "leave", dictationId });
  } finally {
    server.kill();
  }
});
