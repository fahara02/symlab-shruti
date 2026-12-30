import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { gate } from "../src/sankshep-gate.js";

// The gate with synthetic WAVs, a fake ffmpeg (copies its input to its output) and a fake
// recogniser (a transcript per clip name; one word dropped when the path holds a marker). No
// provider is called, and no recording is used.

const BIN = fileURLToPath(new URL("../bin/sankshep-gate.js", import.meta.url));
const node = JSON.stringify(process.execPath);

/** A mono 16 kHz PCM16 WAV of a tone (synthetic). */
function wav(seconds, hz) {
  const n = 16_000 * seconds;
  const data = Buffer.alloc(n * 2);
  for (let i = 0; i < n; i++) data.writeInt16LE(Math.round(8_000 * Math.sin((2 * Math.PI * hz * i) / 16_000)), i * 2);
  const head = Buffer.alloc(44);
  head.write("RIFF", 0);
  head.writeUInt32LE(36 + data.length, 4);
  head.write("WAVEfmt ", 8);
  head.writeUInt32LE(16, 16);
  head.writeUInt16LE(1, 20);
  head.writeUInt16LE(1, 22);
  head.writeUInt32LE(16_000, 24);
  head.writeUInt32LE(32_000, 28);
  head.writeUInt16LE(2, 32);
  head.writeUInt16LE(16, 34);
  head.write("data", 36);
  head.writeUInt32LE(data.length, 40);
  return Buffer.concat([head, data]);
}

const TEXTS = {
  one: "please call the north office before noon on friday",
  two: "the blue folder holds forty two pages of notes",
  three: "send the quarterly figures to the finance team today",
};

function fixture() {
  const dir = mkdtempSync(join(tmpdir(), "gate-test-"));
  const clips = join(dir, "clips");
  spawnSync(process.execPath, ["-e", `require("fs").mkdirSync(${JSON.stringify(clips)})`]);
  let hz = 220;
  for (const id of Object.keys(TEXTS)) writeFileSync(join(clips, `${id}.wav`), wav(1, (hz += 110)));
  const references = join(dir, "references.jsonl");
  const keyterms = { one: ["north office"], two: ["blue folder"], three: ["finance team"] };
  writeFileSync(references, Object.entries(TEXTS).map(([id, reference]) => JSON.stringify({ id, reference, keyterms: keyterms[id] })).join("\n"));
  const ffmpeg = join(dir, "fake-ffmpeg.mjs");
  writeFileSync(ffmpeg, `import { copyFileSync } from "node:fs";
const args = process.argv.slice(2);
copyFileSync(args[args.indexOf("-i") + 1], args.at(-1));
`);
  const recogniser = join(dir, "fake-recogniser.mjs");
  writeFileSync(recogniser, `import { basename } from "node:path";
const texts = ${JSON.stringify(TEXTS)};
const path = process.argv[2];
const id = basename(path).split(".")[0];
let words = texts[id].split(" ");
const marker = process.env.GATE_DROP;
if (marker && path.includes(marker)) words = words.filter((w, i) => i !== 1);
process.stdout.write(words.join(" ") + "\\n");
`);
  return { dir, clips, references, ffmpeg: `${node} ${JSON.stringify(ffmpeg)}`, recogniser: `${node} ${JSON.stringify(recogniser)}` };
}

function runGate(f, extra = [], env = {}) {
  const args = [BIN, "--clips", f.clips, "--references", f.references, "--recogniser", f.recogniser, "--ffmpeg", f.ffmpeg, "--work", join(f.dir, "work"), ...extra];
  return spawnSync(process.execPath, args, { encoding: "utf8", env: { ...process.env, ...env }, timeout: 120_000 });
}

// covers: REQ-SANKSHEP-040
test("the gate passes when the Opus copies are heard as the PCM, with per-clip and overall rows", () => {
  const f = fixture();
  const out = runGate(f, ["--json"]);
  assert.equal(out.status, 0, out.stderr);
  const result = JSON.parse(out.stdout);
  assert.equal(result.pass, true);
  assert.deepEqual(result.clips.map((c) => c.id), ["one", "three", "two"]);
  for (const rate of ["24", "32"]) {
    assert.equal(result.overall.deltas[rate].wer, 0);
    assert.equal(result.overall.deltas[rate].cer, 0);
    assert.equal(result.overall.deltas[rate].recall, 0);
  }
  const text = runGate(f);
  assert.equal(text.status, 0);
  assert.match(text.stdout, /^clip\tpcm WER/m);
  assert.match(text.stdout, /^overall\t/m);
  assert.match(text.stdout, /PASS/);
});

// covers: REQ-SANKSHEP-041
test("the gate fails when a bitrate raises the WER past the bound or loses a key term, and says which", () => {
  const f = fixture();
  const out = runGate(f, ["--json"], { GATE_DROP: ".24k." });
  assert.equal(out.status, 1, out.stderr);
  const result = JSON.parse(out.stdout);
  assert.equal(result.pass, false);
  assert.ok(result.overall.deltas["24"].wer > 0.5, "one word in each clip dropped at 24 kbps");
  assert.equal(result.overall.deltas["32"].wer, 0, "32 kbps untouched");
  assert.ok(result.reasons.some((r) => r.startsWith("24 kbps: WER rises")));
  assert.ok(result.reasons.some((r) => r.startsWith("24 kbps: key-term recall drops")), "north office, blue folder, finance team lose a word");
  // A looser bound passes the WER, but a key term lost still fails.
  const loose = JSON.parse(runGate(f, ["--json", "--max-wer-rise", "50"], { GATE_DROP: ".24k." }).stdout);
  assert.ok(loose.reasons.every((r) => r.includes("recall")));
});

// covers: REQ-SANKSHEP-042
test("the gate's arithmetic: rises are absolute percentage points against PCM, recall kept or not", () => {
  const clips = [{ id: "a", reference: "one two three four", keyterms: ["three"], heard: { pcm: "one two three four", 24: "one two three for", 32: "one two three four" } }];
  const result = gate(clips, [24, 32]);
  assert.equal(result.overall.variants.pcm.wer, 0);
  assert.equal(result.overall.deltas["24"].wer, 25);
  assert.equal(result.overall.deltas["24"].recall, 0);
  assert.equal(result.pass, false);
  assert.equal(gate(clips, [32]).pass, true);
});

// covers: REQ-SANKSHEP-043
test("usage and tool errors exit with 2, and a real ffmpeg round trip works where ffmpeg is installed", (t) => {
  const f = fixture();
  assert.equal(spawnSync(process.execPath, [BIN], { encoding: "utf8" }).status, 2);
  assert.equal(runGate(f, ["--bitrates", "0"]).status, 2);
  assert.equal(runGate({ ...f, ffmpeg: `${node} -e "process.exit(3)"` }).status, 2, "a failing ffmpeg is a tool error");
  const probe = spawnSync("ffmpeg", ["-hide_banner", "-encoders"], { encoding: "utf8" });
  if (probe.status !== 0 || !probe.stdout.includes("libopus")) {
    t.skip("ffmpeg with libopus is not on PATH");
    return;
  }
  const real = runGate({ ...f, ffmpeg: "ffmpeg" }, ["--json"]);
  assert.equal(real.status, 0, real.stderr);
  assert.equal(JSON.parse(real.stdout).pass, true, "the fake recogniser hears every copy the same");
});
