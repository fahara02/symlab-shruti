// Runs the tests of @fhr-den/symlab-shruti (npm/shruti/test) against this package: the same
// tests through both packages. npm/shruti/test/subject.js imports the index.js that
// SHRUTI_SUBJECT names.
import { spawnSync } from "node:child_process";
import { readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

const tests = fileURLToPath(new URL("../../shruti/test/", import.meta.url));
const files = readdirSync(tests)
  .filter((name) => name.endsWith(".test.js"))
  .map((name) => tests + name);
const subject = fileURLToPath(new URL("../index.js", import.meta.url));
const run = spawnSync(process.execPath, ["--test", ...files], {
  stdio: "inherit",
  env: { ...process.env, SHRUTI_SUBJECT: subject },
});
process.exit(run.status ?? 1);
