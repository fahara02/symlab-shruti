// Bundlers and Content-Security-Policy, the package's side: the default worker URL is written
// where Vite and webpack 5 find it, `workerUrl` still wins, the shared worker's name is fixed,
// nothing is inline, blob: or data:, and the worker file is exported. The real Vite production
// build under a strict policy is vite-csp.test.js.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

const root = new URL("../", import.meta.url);
const read = (path) => readFileSync(new URL(path, root), "utf8");
const pkg = JSON.parse(read("package.json"));
const WORKER = new URL("src/worker.js", root).href;

const locks = {
  request(name, a, b) {
    const callback = typeof a === "function" ? a : b;
    return Promise.resolve(callback({ name }));
  },
};

/** Records each worker the page makes, and answers `init` with `ready` like the real one. */
function recorder() {
  const made = [];
  class Port {
    postMessage(message) {
      if (message.t === "init") setTimeout(() => this.onmessage?.({ data: { t: "ready" } }), 0);
    }
    start() {}
    close() {}
    terminate() {}
  }
  class FakeWorker extends Port {
    constructor(url, options) {
      super();
      made.push({ kind: "Worker", url: String(url), options });
    }
  }
  class FakeSharedWorker {
    constructor(url, options) {
      made.push({ kind: "SharedWorker", url: String(url), options });
      this.port = new Port();
    }
  }
  return { made, FakeWorker, FakeSharedWorker };
}

/** Opens the page's side with these globals, and gives back the workers it made. */
async function open(globals, options = {}) {
  const saved = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  Object.defineProperty(globalThis, "navigator", { value: { locks }, configurable: true });
  Object.assign(globalThis, globals);
  try {
    const { openShrutiBrowser } = await import("../index.js");
    const api = await openShrutiBrowser({ url: "http://hub", cutting: "engine", ...options });
    await api.close();
  } finally {
    for (const name of Object.keys(globals)) delete globalThis[name];
    if (saved) Object.defineProperty(globalThis, "navigator", saved);
  }
}

// covers: REQ-BUNDLE-001
test("the default worker URL is written inside new SharedWorker and new Worker, with literal options", () => {
  const source = read("index.js");
  const url = String.raw`new URL\("\./src/worker\.js", import\.meta\.url\)`;
  assert.match(source, new RegExp(String.raw`new SharedWorker\(${url}, \{ type: "module", name: "symlab-shruti-v1" \}\)`));
  assert.match(source, new RegExp(String.raw`new Worker\(${url}, \{ type: "module" \}\)`));
});

// covers: REQ-BUNDLE-001
test("by default one shared worker beside the package, named symlab-shruti-v1; without SharedWorker a module worker", async () => {
  const shared = recorder();
  await open({ SharedWorker: shared.FakeSharedWorker, Worker: shared.FakeWorker });
  assert.deepEqual(shared.made, [{ kind: "SharedWorker", url: WORKER, options: { type: "module", name: "symlab-shruti-v1" } }]);
  const dedicated = recorder();
  await open({ Worker: dedicated.FakeWorker });
  assert.deepEqual(dedicated.made, [{ kind: "Worker", url: WORKER, options: { type: "module" } }]);
});

// covers: REQ-BUNDLE-002
test("workerUrl still chooses the worker, shared or dedicated, under the same name", async () => {
  const shared = recorder();
  await open({ SharedWorker: shared.FakeSharedWorker, Worker: shared.FakeWorker }, { workerUrl: "/static/shruti/worker.js" });
  assert.deepEqual(shared.made, [{ kind: "SharedWorker", url: "/static/shruti/worker.js", options: { type: "module", name: "symlab-shruti-v1" } }]);
  const dedicated = recorder();
  await open({ Worker: dedicated.FakeWorker }, { workerUrl: new URL("https://app.example/w.js") });
  assert.deepEqual(dedicated.made, [{ kind: "Worker", url: "https://app.example/w.js", options: { type: "module" } }]);
});

// covers: REQ-BUNDLE-003
test("nothing in the package makes an inline, blob: or data: script, or evaluates a string", () => {
  const files = ["index.js", ...readdirSync(new URL("src/", root)).filter((name) => name.endsWith(".js")).map((name) => `src/${name}`)];
  for (const file of files) assert.doesNotMatch(read(file), /createObjectURL|["'`]blob:|["'`]data:|\beval\(|new Function\(/, file);
});

// covers: REQ-BUNDLE-004
test("the worker is exported and published, and every import it makes is a package file or a declared dependency", () => {
  assert.equal(pkg.exports["./worker"], "./src/worker.js");
  assert.equal(pkg.exports["./worker.js"], "./src/worker.js");
  assert.ok(pkg.files.includes("src"));
  assert.ok(pkg.sideEffects.includes("./src/worker.js"));
  const declared = new Set([...Object.keys(pkg.dependencies), ...Object.keys(pkg.peerDependencies)]);
  const seen = new Set();
  const visit = (file) => {
    if (seen.has(file)) return;
    seen.add(file);
    for (const [, spec] of read(file).matchAll(/^import[^;]*?from\s*"([^"]+)"/gms)) {
      if (spec.startsWith(".")) visit(new URL(spec, new URL(file, root)).href.slice(root.href.length));
      else assert.ok(declared.has(spec), `${file} imports ${spec}, which package.json does not declare`);
    }
  };
  visit("src/worker.js");
  assert.ok(seen.size > 5, "the worker's own files were followed");
});
