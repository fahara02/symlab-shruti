// After wasm-pack: copies the licence next to the package and removes what wasm-pack writes
// that the package does not ship (its .gitignore, which would hide pkg/ from npm pack).
import { copyFileSync, rmSync } from "node:fs";

const here = new URL("../", import.meta.url);
copyFileSync(new URL("../../LICENSE", here), new URL("LICENSE", here));
for (const name of [".gitignore", "package.json", "README.md", "shruti_wasm.d.ts"]) {
  rmSync(new URL(`pkg/${name}`, here), { force: true });
}
