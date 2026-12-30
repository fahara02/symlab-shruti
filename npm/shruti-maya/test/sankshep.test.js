import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { runScenario, recounts } from "../src/run.js";
import { SCENARIOS } from "../src/scenarios/index.js";
import { encodeFake } from "../src/sankshep-codec.js";

const DECODER = fileURLToPath(new URL("../src/sankshep-fake-decoder.js", import.meta.url));

/** Frames on stdout: u32 length, then the body. Resolves the first `count` bodies. */
function readFrames(child, count) {
  return new Promise((resolve, reject) => {
    let buffered = Buffer.alloc(0);
    const bodies = [];
    child.stdout.on("data", (chunk) => {
      buffered = Buffer.concat([buffered, chunk]);
      while (buffered.length >= 4 && buffered.length >= 4 + buffered.readUInt32LE(0)) {
        const length = buffered.readUInt32LE(0);
        bodies.push(buffered.subarray(4, 4 + length));
        buffered = buffered.subarray(4 + length);
        if (bodies.length === count) resolve(bodies);
      }
    });
    child.on("error", reject);
  });
}

function request(id, preSkip, samples, packets) {
  const parts = [Buffer.alloc(16)];
  parts[0].writeUInt32LE(id, 0);
  parts[0].writeUInt32LE(preSkip, 4);
  parts[0].writeUInt32LE(samples, 8);
  parts[0].writeUInt32LE(packets.length, 12);
  for (const p of packets) {
    const head = Buffer.alloc(2);
    head.writeUInt16LE(p.length, 0);
    parts.push(head, p);
  }
  const body = Buffer.concat(parts);
  const head = Buffer.alloc(4);
  head.writeUInt32LE(body.length, 0);
  return Buffer.concat([head, body]);
}

// covers: REQ-SANKSHEP-044
test("Maya's fake decoder speaks the hub's decoder protocol: a hello, exact samples from pre-skip on, a refusal, and an exit at end of input", async () => {
  const child = spawn(process.execPath, [DECODER], { stdio: ["pipe", "pipe", "inherit"] });
  const frames = readFrames(child, 3);
  const pcm = new Int16Array(700).map((_, i) => i - 350);
  const packets = encodeFake(pcm).map((b) => Buffer.from(b));
  child.stdin.write(request(7, 20, 600, packets));
  child.stdin.write(request(8, 0, 701, packets));
  const [hello, ok, refused] = await frames;
  assert.equal(JSON.parse(hello.toString("utf8")).ready, true);
  assert.deepEqual([ok.readUInt32LE(0), ok.readUInt8(4), ok.readUInt32LE(5)], [7, 0, 600]);
  const samples = new Int16Array(ok.buffer.slice(ok.byteOffset + 9, ok.byteOffset + 9 + 1200));
  assert.deepEqual([...samples], [...pcm.slice(20, 620)]);
  assert.deepEqual([refused.readUInt32LE(0), refused.readUInt8(4), refused.readUInt32LE(5)], [8, 1, 0], "too short: refused");
  const exited = new Promise((resolve) => child.on("exit", resolve));
  child.stdin.end();
  assert.equal(await exited, 0);
});

// covers: REQ-SANKSHEP-045
test("S20 on the fake hub: Sankshep parts survive a reconnect and a re-home with nothing lost", async () => {
  const s20 = SCENARIOS.find((s) => s.id === "S20");
  const result = await runScenario(s20, { hub: "fake", seed: 3 });
  for (const recount of recounts.splice(0)) await recount.close();
  const red = result.checks.filter((c) => c.ok === false);
  assert.equal(result.status, "ok", JSON.stringify(red));
  for (const name of ["parts went as Sankshep, and the hub took them", "re-home to a new dictation"]) {
    assert.ok(result.checks.some((c) => c.name === name && c.ok === true), name);
  }
});
