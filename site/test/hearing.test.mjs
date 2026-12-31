/**
 * The local model, alone: the hearing worker loads sherpa-onnx and Zipformer from their publishers, checks them, and
 * hears the synthesized sample of Anna in headless Chromium.
 */
import { test } from "node:test";
import assert from "node:assert/strict";
import { openLab, serveSite } from "./helpers.mjs";

test("the hearing worker hears the synthesized sample with the local model", { timeout: 240_000 }, async () => {
  const server = await serveSite();
  const lab = await openLab(server.origin, "/blank");
  try {
    const text = await lab.page.evaluate(async () => {
      const { runtime, models } = await import("./sources.js");
      const worker = new Worker("./hearing-worker.js");
      const answer = (type) =>
        new Promise((resolve, reject) => {
          worker.addEventListener("message", ({ data }) => {
            if (data.type === type) resolve(data);
            if (data.type === "failed") reject(new Error(data.message));
          });
        });
      const ready = answer("ready");
      worker.postMessage({
        type: "load",
        runtime,
        modelName: "zipformer",
        model: models.zipformer,
        recognisers: [{ name: "greedy", decoding: "greedy_search" }],
      });
      await ready;
      const bytes = await (await fetch("./samples/anna.mp3")).arrayBuffer();
      const context = new OfflineAudioContext(1, 16_000 * 10, 16_000);
      const audio = await context.decodeAudioData(bytes);
      const floats = audio.getChannelData(0);
      const pcm = new Int16Array(floats.length);
      for (let i = 0; i < floats.length; i++) pcm[i] = Math.max(-32768, Math.min(32767, Math.round(floats[i] * 32767)));
      const heard = answer("heard");
      worker.postMessage({ type: "hear", job: 1, name: "greedy", pcm, sampleRate: 16_000 });
      return (await heard).text;
    });
    assert.match(text.toLowerCase(), /my name is anna/);
    assert.match(text.toLowerCase(), /calm year/);
    assert.deepEqual(lab.problems, []);
  } finally {
    await lab.close();
    await server.close();
  }
});
