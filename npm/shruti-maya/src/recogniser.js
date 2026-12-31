// The scripted recogniser: what it "hears" in a part and how long it takes, from the seed. The
// fake hub calls it in process; for the real hub, Maya serves it over HTTP as an `http-json`
// recogniser (a WAV in, `{ "text": … }` out), so both hubs hear through the same script.
//
// It never invents words: a part whose sound has no voice (mean level under SILENCE_MEAN) is
// answered with empty text, and every call is logged (length, level, word list) so a scenario
// can check that no silence and no scrap under 250 ms reached it. With `speakers`, it also says
// who spoke each word, as a recogniser's diarization does: the words spread evenly over the clip,
// the first `wordsOfFirst(n)` by "spk_0" and the rest by "spk_1".

/** The words of the first speaker of a part of `n` words: always more than the second's. */
export function wordsOfFirst(n) {
  return Math.min(n, Math.ceil((n + 1) / 2));
}

import http from "node:http";
import { createHash } from "node:crypto";

export const SILENCE_MEAN = 120;
const WORDS = ["valve", "pressure", "reads", "twelve", "bar", "the", "left", "gauge", "is", "cracked", "pump", "four", "closed", "open", "north", "line"];

/** Mean absolute level of 16-bit samples. */
function meanAbs(samples) {
  let abs = 0;
  for (const s of samples) abs += Math.abs(s);
  return samples.length === 0 ? 0 : abs / samples.length;
}

/**
 * A script from a generator. `latency`: [lo, hi] ms per call; `failChance`: the chance a call
 * fails (a 503 over HTTP); `down(name)`: whether that recogniser is down now.
 */
export function script(rand, { latency = [20, 120], failChance = 0, down = () => false, speakers = false } = {}) {
  const calls = [];
  const delays = rand.fork("latency");
  const failures = rand.fork("failures");
  return {
    calls,
    /** Hears samples: `{ text, latencyMs, fail }`; the text follows from the sound alone. */
    hear(samples, { wordList = [], name = "maya" } = {}) {
      const level = meanAbs(samples);
      const latencyMs = delays.int(latency[0], latency[1]);
      const fail = down(name) || failures.chance(failChance);
      calls.push({ at: Date.now(), name, length: samples.length, level, wordList: [...wordList], fail });
      if (fail) return { text: null, latencyMs, fail: true };
      if (level < SILENCE_MEAN) return { text: "", latencyMs, fail: false };
      // The same sound gives the same words in any dictation (its digest picks them).
      const digest = createHash("sha256").update(new Uint8Array(samples.buffer, samples.byteOffset, samples.byteLength)).digest();
      const count = 2 + (digest[0] % 5);
      const words = [];
      for (let i = 0; i < count; i++) words.push(WORDS[digest[1 + i] % WORDS.length]);
      const answer = { text: words.join(" "), latencyMs, fail: false };
      if (speakers) {
        const seconds = samples.length / 16_000;
        const first = wordsOfFirst(words.length);
        answer.words = words.map((text, i) => ({
          text,
          start: Number(((i * seconds) / words.length).toFixed(3)),
          end: Number((((i + 1) * seconds) / words.length).toFixed(3)),
          speaker: i < first ? "spk_0" : "spk_1",
        }));
      }
      return answer;
    },
  };
}

/** Samples of a 16-bit mono WAV body (after its header). */
function wavSamples(body) {
  // The data chunk: find "data" and read its length.
  let at = 12;
  while (at + 8 <= body.length) {
    const id = body.toString("ascii", at, at + 4);
    const size = body.readUInt32LE(at + 4);
    if (id === "data") {
      const start = at + 8;
      const bytes = body.subarray(start, Math.min(body.length, start + size));
      const copy = new Uint8Array(bytes.length);
      copy.set(bytes);
      return new Int16Array(copy.buffer, 0, Math.floor(copy.length / 2));
    }
    at += 8 + size + (size % 2);
  }
  return new Int16Array(0);
}

/**
 * Serves the script over HTTP for the real hub: POST with the WAV as the body (`body = "raw"`),
 * key terms in the query (`word_list = { sent = "query", name = "keyterms" }`). Resolves with
 * `{ url, close() }`.
 */
export function serveScript(hearing, name = "maya") {
  const server = http.createServer((request, response) => {
    const chunks = [];
    request.on("data", (chunk) => chunks.push(chunk));
    request.on("end", () => {
      const address = new URL(request.url, "http://local");
      const wordList = address.searchParams.getAll("keyterms");
      const samples = wavSamples(Buffer.concat(chunks));
      const answer = hearing.hear(samples, { wordList, name });
      setTimeout(() => {
        if (answer.fail) {
          response.writeHead(503, { "content-type": "application/json" });
          response.end(JSON.stringify({ error: "down" }));
          return;
        }
        response.writeHead(200, { "content-type": "application/json" });
        response.end(JSON.stringify(answer.words ? { text: answer.text, words: answer.words } : { text: answer.text }));
      }, answer.latencyMs);
    });
  });
  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      resolve({ url: `http://127.0.0.1:${port}/hear`, close: () => new Promise((done) => server.close(() => done())), server });
    });
  });
}
