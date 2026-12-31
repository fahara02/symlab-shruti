/**
 * Builds the Shruti lab into _site/ for GitHub Pages.
 *
 *   npm run build
 *
 * The page's own code is bundled with esbuild. Ison's worklet and worker are copied beside it, because Ison loads them
 * by URL. The Shruti engine comes from @fhr-den/symlab-shruti; its WebAssembly file is copied beside the bundle.
 * No model or runtime of a third party is copied: the page fetches those from their publishers. The two sample clips
 * (src/samples/) are synthesized by tools/make-samples.sh and served by the site.
 */
import { cp, mkdir, rm, readdir } from "node:fs/promises";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { build } from "esbuild";

const here = dirname(fileURLToPath(import.meta.url));
const out = join(here, "_site");
const source = join(here, "src");

/** Where the engine package is: the installed one, or this repository's own build of it. */
function enginePackage() {
  const candidates = [
    process.env.SHRUTI_PACKAGE,
    join(here, "..", "npm", "shruti"),
    join(here, "node_modules", "@fhr-den", "symlab-shruti"),
  ];
  return candidates.find((path) => path && existsSync(join(path, "package.json")));
}

/** The package finds its WebAssembly at `pkg/…` next to the code that imports it: the bundle, here. */
async function copyEngineWasm(packageDir) {
  const files = await readdir(join(packageDir, "pkg"));
  const wasm = files.filter((name) => name.endsWith(".wasm"));
  if (wasm.length === 0) throw new Error(`${packageDir}/pkg holds no .wasm: build the package first`);
  await mkdir(join(out, "pkg"), { recursive: true });
  for (const file of wasm) await cp(join(packageDir, "pkg", file), join(out, "pkg", file));
}

await rm(out, { recursive: true, force: true });
await mkdir(out, { recursive: true });

const engine = process.env.SHRUTI_PROBE ? undefined : enginePackage();
if (!engine && !process.env.SHRUTI_PROBE) {
  throw new Error("@fhr-den/symlab-shruti not found: build npm/shruti first, or set SHRUTI_PACKAGE");
}

const common = {
  bundle: true,
  minify: true,
  sourcemap: true,
  target: ["chrome110", "firefox115", "safari16"],
  legalComments: "none",
  logLevel: "warning",
};

if (engine) await build({
  ...common,
  entryPoints: [join(source, "main.js")],
  outfile: join(out, "main.js"),
  format: "esm",
  alias: { "@fhr-den/symlab-shruti": engine },
  loader: { ".wasm": "file" },
  assetNames: "[name]",
});
await build({
  ...common,
  entryPoints: [join(source, "hearing", "worker.js")],
  outfile: join(out, "hearing-worker.js"),
  format: "iife",
});

// The pinned list on its own, for the browser tests of single modules.
await build({ ...common, entryPoints: [join(source, "hearing", "sources.js")], outfile: join(out, "sources.js"), format: "esm" });

if (engine) await copyEngineWasm(engine);
for (const file of ["index.html", "styles.css", "fonts", "assets", "samples"]) {
  if (existsSync(join(source, file))) await cp(join(source, file), join(out, file), { recursive: true });
}
// The documentation pages, written by build-docs.mjs into site/docs/, are served under docs/.
if (existsSync(join(here, "docs"))) await cp(join(here, "docs"), join(out, "docs"), { recursive: true });

// Ison's worklet and worker are loaded by URL; each is bundled into one file of its own.
const ison = join(here, "node_modules", "@fhr-den", "symlab-ison", "dist");
for (const file of ["worklet.js", "worker.js"]) {
  await build({ ...common, entryPoints: [join(ison, file)], outfile: join(out, "ison", file), format: "esm" });
}

console.log(`Shruti lab built at ${out} (engine from ${engine})`);
