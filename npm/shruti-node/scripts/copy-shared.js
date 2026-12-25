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
