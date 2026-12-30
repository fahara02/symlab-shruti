// Module hooks (node:module register): each emulated tab and worker gets its own instance of the
// engine's modules, and its own globals. A module of the engine imported as `…?scope=<id>` is
// loaded with one line put before its first line, which binds the browser globals it uses to its
// scope's (navigator, indexedDB, timers, WebSocket, self …), and its own imports carry the same
// scope. Line numbers do not move. The engine's bare imports are resolved here: Ison's sink to
// Maya's copy of its contract, the Shruti client to the repository's own client, through a tap.

let roots = null;

export async function initialize(data) {
  roots = data;
}

const scoped = (url) => url.startsWith(roots.browser) || url.startsWith(roots.client) || roots.scopedFiles.some((f) => url.startsWith(f));

function scopeOf(url) {
  if (!url) return null;
  const at = url.indexOf("?scope=");
  return at < 0 ? null : url.slice(at + 7).split("&")[0];
}

export async function resolve(specifier, context, next) {
  const scope = scopeOf(context.parentURL);
  if (scope && context.parentURL && scoped(context.parentURL)) {
    if (specifier === "@fhr-den/symlab-ison") return { url: `${roots.isonSink}?scope=${scope}`, shortCircuit: true };
    if (specifier === "@fhr-den/symlab-shruti-client") return { url: `${roots.clientTap}?scope=${scope}`, shortCircuit: true };
    if (specifier.startsWith(".")) {
      const url = new URL(specifier, context.parentURL);
      url.search = "";
      const plain = url.href;
      if (scoped(plain) || plain === roots.scopeModule) return { url: `${plain}?scope=${scope}`, shortCircuit: true };
    }
  }
  return next(specifier, context);
}

const NAMES = ["globalThis", "self", "navigator", "indexedDB", "SharedWorker", "Worker", "WebSocket", "fetch", "setTimeout", "setInterval", "clearTimeout", "clearInterval", "performance"];

export async function load(url, context, next) {
  const scope = scopeOf(url);
  if (!scope || !scoped(url.split("?")[0])) return next(url, context);
  const loaded = await next(url, { ...context, format: "module" });
  const source = typeof loaded.source === "string" ? loaded.source : new TextDecoder().decode(loaded.source);
  const prelude = `import __mayaScope from ${JSON.stringify(`${roots.scopeModule}?scope=${scope}`)};const ${NAMES.map((n) => `${n}=__mayaScope.${n}`).join(",")};`;
  // The worker's coordinator, exported for Maya to read its counters (appended: no line moves).
  const tail = url.split("?")[0].endsWith("/shruti-browser/src/worker.js") ? "\n;export { coordinator as __mayaCoordinator };\n" : "";
  return { format: "module", source: prelude + source + tail, shortCircuit: true };
}
