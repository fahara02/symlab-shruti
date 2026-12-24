/**
 * The hearing worker: sherpa-onnx's WebAssembly runtime, with local models, off the page's thread. It decodes one
 * clip at a time. The runtime and every model file are fetched from their publishers and checked by SHA-256 first.
 *
 * Messages in:  {type: "load", runtime, model, recognisers: [{name, decoding}]}
 *               {type: "hear", job, name, pcm: Int16Array, sampleRate}
 * Messages out: {type: "progress", what, loaded, total} {type: "ready"} {type: "failed", job?, message}
 *               {type: "heard", job, text, tokens?, timestamps?, ms}
 */
import { fetchPinned } from "./fetch-pinned.js";

/* global importScripts, OfflineRecognizer */

/** @type {any} The emscripten module, once its runtime is up. */
let runtimeModule;
const recognisers = new Map();
let queue = Promise.resolve();

const post = (message) => self.postMessage(message);
const progress = (what) => (loaded, total) => post({ type: "progress", what, loaded, total });

/** Runs a checked script in this worker's global scope. */
function runScript(bytes) {
  const url = URL.createObjectURL(new Blob([bytes], { type: "text/javascript" }));
  try {
    importScripts(url);
  } finally {
    URL.revokeObjectURL(url);
  }
}

/**
 * Starts the runtime. The publisher's build carries a data package with another model; it is answered with an empty
 * package, so that only the files this page chose are ever fetched.
 */
async function startRuntime(runtime) {
  if (runtimeModule) return runtimeModule;
  const [glue, wasm, api] = await Promise.all([
    fetchPinned(runtime.glue, progress("runtime glue")),
    fetchPinned(runtime.wasm, progress("runtime")),
    fetchPinned(runtime.api, progress("runtime api")),
  ]);
  await new Promise((resolve, reject) => {
    self.Module = {
      wasmBinary: wasm,
      getPreloadedPackage: () => new ArrayBuffer(0),
      locateFile: (path) => path,
      print: () => undefined,
      printErr: () => undefined,
      onRuntimeInitialized: resolve,
      onAbort: (why) => reject(new Error(`the runtime stopped: ${why}`)),
    };
    runScript(glue);
  });
  runScript(api);
  runtimeModule = self.Module;
  return runtimeModule;
}

/** Writes a model's files into the runtime's memory file system, under its own folder. */
async function storeModel(module, name, model) {
  const folder = `/models/${name}`;
  module.FS_createPath("/", folder.slice(1), true, true);
  for (const [file, pinned] of Object.entries(model.files)) {
    const bytes = await fetchPinned(pinned, progress(file));
    module.FS_createDataFile(folder, file, new Uint8Array(bytes), true, false, false);
  }
  return folder;
}

function modelConfig(model, folder) {
  const config = { tokens: `${folder}/tokens.txt`, numThreads: 1, debug: 0, provider: "cpu" };
  if (model.kind === "transducer") {
    config.transducer = {
      encoder: `${folder}/encoder.onnx`,
      decoder: `${folder}/decoder.onnx`,
      joiner: `${folder}/joiner.onnx`,
    };
    config.modelType = "transducer";
  } else {
    config.moonshine = {
      preprocessor: `${folder}/preprocess.onnx`,
      encoder: `${folder}/encode.onnx`,
      uncachedDecoder: `${folder}/uncached_decode.onnx`,
      cachedDecoder: `${folder}/cached_decode.onnx`,
    };
  }
  return config;
}

async function load({ runtime, modelName, model, recognisers: wanted }) {
  const module = await startRuntime(runtime);
  const folder = await storeModel(module, modelName, model);
  for (const { name, decoding } of wanted) {
    const config = {
      featConfig: { sampleRate: 16_000, featureDim: 80 },
      modelConfig: modelConfig(model, folder),
      decodingMethod: decoding,
      maxActivePaths: 4,
    };
    recognisers.set(name, new OfflineRecognizer(config, module));
  }
}

function hear({ name, pcm, sampleRate }) {
  const recogniser = recognisers.get(name);
  if (!recogniser) throw new Error(`no recogniser named ${name}`);
  const samples = new Float32Array(pcm.length);
  for (let index = 0; index < pcm.length; index++) samples[index] = pcm[index] / 32768;
  const stream = recogniser.createStream();
  try {
    stream.acceptWaveform(sampleRate, samples);
    recogniser.decode(stream);
    const result = recogniser.getResult(stream);
    return {
      text: String(result.text ?? "").trim(),
      tokens: Array.isArray(result.tokens) ? result.tokens.map(String) : undefined,
      timestamps: Array.isArray(result.timestamps) ? result.timestamps.map(Number) : undefined,
    };
  } finally {
    stream.free();
  }
}

self.onmessage = ({ data }) => {
  queue = queue.then(async () => {
    if (data.type === "load") {
      try {
        await load(data);
        post({ type: "ready", modelName: data.modelName });
      } catch (error) {
        post({ type: "failed", modelName: data.modelName, message: String(error?.message ?? error) });
      }
      return;
    }
    if (data.type !== "hear") return;
    const started = performance.now();
    try {
      const { text, tokens, timestamps } = hear(data);
      post({ type: "heard", job: data.job, text, tokens, timestamps, ms: Math.round(performance.now() - started) });
    } catch (error) {
      post({ type: "failed", job: data.job, message: String(error?.message ?? error) });
    }
  });
};
