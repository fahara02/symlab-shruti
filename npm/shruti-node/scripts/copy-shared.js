// Copies what this package shares with @fhr-den/symlab-shruti: the JavaScript API over a raw
// binding (dictation.js), the type declarations (index.d.ts) and the licence. The copies are
// not committed; npm/shruti holds the one source.
import { copyFileSync, readFileSync, writeFileSync } from "node:fs";

const here = new URL("../", import.meta.url);
const wasmPackage = new URL("../shruti/", here);

copyFileSync(new URL("dictation.js", wasmPackage), new URL("dictation.js", here));
copyFileSync(new URL("../../LICENSE", here), new URL("LICENSE", here));
const types = readFileSync(new URL("index.d.ts", wasmPackage), "utf8");
const header =
  "// The same declarations as @fhr-den/symlab-shruti: this package has the same API over the\n" +
  "// same engine, as a native addon. Copied from npm/shruti/index.d.ts when the package is built.\n";
writeFileSync(new URL("index.d.ts", here), header + types);

// Every platform package carries this package's version, and this package asks for exactly
// that version of each: one version for all six, so they can never be published apart.
const main = JSON.parse(readFileSync(new URL("package.json", here), "utf8"));
for (const name of Object.keys(main.optionalDependencies ?? {})) {
  main.optionalDependencies[name] = main.version;
  const platform = name.replace("@fhr-den/symlab-shruti-node-", "");
  const file = new URL(`npm/${platform}/package.json`, here);
  const manifest = JSON.parse(readFileSync(file, "utf8"));
  manifest.version = main.version;
  writeFileSync(file, `${JSON.stringify(manifest, null, 2)}\n`);
}
writeFileSync(new URL("package.json", here), `${JSON.stringify(main, null, 2)}\n`);
