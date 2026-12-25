// After `napi build`: copies the addon into its platform package's folder, ready for
// `npm publish` there.
import { copyFileSync, existsSync, readdirSync } from "node:fs";

const here = new URL("../", import.meta.url);
for (const name of readdirSync(here)) {
  const match = /^shruti-node\.(.+)\.node$/.exec(name);
  if (match && existsSync(new URL(`npm/${match[1]}/`, here))) {
    copyFileSync(new URL(name, here), new URL(`npm/${match[1]}/${name}`, here));
  }
}
