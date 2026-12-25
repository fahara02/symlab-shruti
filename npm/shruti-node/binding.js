// Finds the native addon for this platform and loads it. The napi-rs layout: one package per
// platform, each holding one `shruti-node.<platform>.node` file, listed as optional dependencies
// so that npm installs only the one that fits. Tried in order:
//
// 1. the file the SHRUTI_NODE_ADDON variable names, for a build of your own;
// 2. `shruti-node.<platform>.node` next to this file, where a local build puts it;
// 3. the package `@fhr-den/symlab-shruti-node-<platform>`.
//
// When none loads, the Error names the platform, what was tried and why each failed.
import { createRequire } from "node:module";
import { existsSync } from "node:fs";

const require = createRequire(import.meta.url);

/** The platforms with a prebuilt addon: `process.platform-process.arch` to its package suffix. */
export const PLATFORMS = {
  "linux-x64": "linux-x64-gnu",
  "linux-arm64": "linux-arm64-gnu",
  "win32-x64": "win32-x64-msvc",
  "darwin-x64": "darwin-x64",
  "darwin-arm64": "darwin-arm64",
};

/** True on Linux with the GNU C library; the prebuilt Linux addons need it (not musl). */
function hasGlibc() {
  const header = process.report?.getReport?.()?.header;
  return typeof header?.glibcVersionRuntime === "string";
}

/** The package suffix for this platform, or undefined when no prebuilt addon fits it. */
export function platformSuffix(platform = process.platform, arch = process.arch, glibc = hasGlibc) {
  const suffix = PLATFORMS[`${platform}-${arch}`];
  if (suffix === undefined) return undefined;
  if (platform === "linux" && !glibc()) return undefined;
  return suffix;
}

/** Loads the addon, or throws an Error that says what was tried. */
export function loadBinding() {
  const suffix = platformSuffix();
  const tried = [];
  const candidates = [];
  if (process.env.SHRUTI_NODE_ADDON) candidates.push(process.env.SHRUTI_NODE_ADDON);
  if (suffix !== undefined) {
    const local = new URL(`./shruti-node.${suffix}.node`, import.meta.url);
    if (existsSync(local)) candidates.push(local.pathname.replace(/^\/([A-Za-z]:)/, "$1"));
    candidates.push(`@fhr-den/symlab-shruti-node-${suffix}`);
  }
  for (const candidate of candidates) {
    try {
      return require(candidate);
    } catch (error) {
      tried.push(`  ${candidate}: ${error.message.split("\n")[0]}`);
    }
  }
  const libc = process.platform === "linux" ? (hasGlibc() ? " (glibc)" : " (not glibc)") : "";
  const here = `${process.platform}-${process.arch}${libc}`;
  const supported = Object.values(PLATFORMS).join(", ");
  const lines = [
    `@fhr-den/symlab-shruti-node: no native addon loads on ${here}.`,
    suffix === undefined
      ? `No prebuilt addon fits this platform; prebuilt: ${supported}.`
      : `Install the platform package @fhr-den/symlab-shruti-node-${suffix} (npm skips optional dependencies with --no-optional or --omit=optional).`,
    ...(tried.length > 0 ? ["Tried:", ...tried] : []),
    "The WebAssembly package @fhr-den/symlab-shruti has the same API and runs everywhere.",
  ];
  throw new Error(lines.join("\n"));
}
