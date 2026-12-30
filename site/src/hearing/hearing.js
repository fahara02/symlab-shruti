/**
 * The page's side of the hearing workers. Each model runs in a worker of its own, with sherpa-onnx's runtime; a
 * recogniser is a model with a decoding method. Clips are decoded one at a time per worker.
 */
import { models, runtime } from "./sources.js";

/** The recognisers this page can offer, by the name the engine's settings give them. */
export const RECOGNISERS = {
  zipformer: { model: "zipformer", decoding: "greedy_search", title: "Zipformer small, greedy search" },
  "zipformer-beam": { model: "zipformer", decoding: "modified_beam_search", title: "Zipformer small, beam search" },
  moonshine: { model: "moonshine", decoding: "greedy_search", title: "Moonshine tiny" },
};

/** A failure to load a model, marked so that the page can say so plainly. */
const modelError = (message) => Object.assign(new Error(message), { stage: "model" });

/** Every byte a model needs, its runtime included: what the progress bar fills to. */
export function bytesFor(modelName) {
  const files = [...Object.values(runtime), ...Object.values(models[modelName].files)];
  return files.reduce((sum, file) => sum + (file.size ?? 0), 0);
}

export class Hearing {
  /** @param {(model: string, file: string, loaded: number, total: number) => void} onProgress */
  constructor(workerUrl, onProgress) {
    this.workerUrl = workerUrl;
    this.onProgress = onProgress;
    /** model name -> {worker, ready: Promise} */
    this.workers = new Map();
    this.jobs = new Map();
    this.nextJob = 1;
  }

  /** Loads a model (once) with the recognisers that use it; resolves when they can hear. */
  load(modelName) {
    const known = this.workers.get(modelName);
    if (known) return known.ready;
    const worker = new Worker(this.workerUrl);
    const names = Object.entries(RECOGNISERS).filter(([, spec]) => spec.model === modelName);
    const ready = new Promise((resolve, reject) => {
      worker.addEventListener("message", ({ data }) => this.#onMessage(modelName, data, resolve, reject));
      worker.addEventListener("error", (event) => reject(modelError(event.message || "The hearing worker failed to start.")));
    });
    worker.postMessage({
      type: "load",
      runtime,
      modelName,
      model: models[modelName],
      recognisers: names.map(([name, spec]) => ({ name, decoding: spec.decoding })),
    });
    this.workers.set(modelName, { worker, ready });
    ready.catch(() => this.workers.delete(modelName));
    return ready;
  }

  isReady(name) {
    return this.workers.get(RECOGNISERS[name]?.model)?.loaded === true;
  }

  #onMessage(modelName, data, resolve, reject) {
    if (data.type === "progress") this.onProgress?.(modelName, `${data.what}`, data.loaded, data.total);
    else if (data.type === "ready") {
      const entry = this.workers.get(data.modelName);
      if (entry) entry.loaded = true;
      resolve();
    } else if (data.type === "failed" && data.job === undefined) reject(modelError(data.message));
    else if (data.type === "heard" || data.type === "failed") {
      const job = this.jobs.get(data.job);
      this.jobs.delete(data.job);
      if (data.type === "heard") {
        job?.resolve({ text: data.text, tokens: data.tokens, timestamps: data.timestamps, ms: data.ms });
      }
      else job?.reject(new Error(data.message));
    }
  }

  /**
   * Hears a clip of 16-bit samples with the named recogniser.
   * @returns {Promise<{text: string, tokens?: string[], timestamps?: number[], ms: number}>}
   */
  async hear(name, pcm, sampleRate) {
    const spec = RECOGNISERS[name];
    if (!spec) throw new Error(`no recogniser named ${name}`);
    const entry = this.workers.get(spec.model);
    if (!entry) throw new Error(`${spec.model} is not loaded`);
    await entry.ready;
    const job = this.nextJob++;
    return new Promise((resolve, reject) => {
      this.jobs.set(job, { resolve, reject });
      // A copy is sent: the engine keeps its sound until the answer is taken.
      entry.worker.postMessage({ type: "hear", job, name, pcm: pcm.slice(), sampleRate });
    });
  }
}
