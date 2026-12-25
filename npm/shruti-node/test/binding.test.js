// The loader picks the platform package that fits, and says clearly when none does.
// covers: REQ-NODE-003
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import { PLATFORMS, platformSuffix } from "../binding.js";

const glibc = () => true;
const musl = () => false;

test("each prebuilt platform maps to its package, and others to none", () => {
  assert.equal(platformSuffix("linux", "x64", glibc), "linux-x64-gnu");
  assert.equal(platformSuffix("linux", "arm64", glibc), "linux-arm64-gnu");
  assert.equal(platformSuffix("win32", "x64", glibc), "win32-x64-msvc");
  assert.equal(platformSuffix("darwin", "x64", glibc), "darwin-x64");
  assert.equal(platformSuffix("darwin", "arm64", glibc), "darwin-arm64");
  assert.equal(platformSuffix("linux", "x64", musl), undefined, "musl has no prebuilt addon");
  assert.equal(platformSuffix("freebsd", "x64", glibc), undefined);
  assert.equal(platformSuffix("win32", "arm64", glibc), undefined);
});

test("the package lists every platform package, each for its own platform", () => {
  const read = (path) => JSON.parse(readFileSync(new URL(path, import.meta.url), "utf8"));
  const main = read("../package.json");
  const suffixes = Object.values(PLATFORMS);
  assert.deepEqual(Object.keys(main.optionalDependencies).sort(), suffixes.map((s) => `@fhr-den/symlab-shruti-node-${s}`).sort());
  for (const [key, suffix] of Object.entries(PLATFORMS)) {
    const platform = read(`../npm/${suffix}/package.json`);
    const [os, cpu] = key.split("-");
    assert.equal(platform.name, `@fhr-den/symlab-shruti-node-${suffix}`);
    assert.equal(platform.version, main.version, "platform packages share the main version");
    assert.equal(main.optionalDependencies[platform.name], main.version);
    assert.deepEqual(platform.os, [os]);
    assert.deepEqual(platform.cpu, [cpu]);
    assert.equal(platform.main, `shruti-node.${suffix}.node`);
    assert.ok(platform.files.includes(platform.main));
  }
});

test("a platform with no addon gets an Error naming it, what was tried and the way out", async () => {
  const { loadBinding } = await import("../binding.js");
  const saved = { arch: process.arch, addon: process.env.SHRUTI_NODE_ADDON };
  Object.defineProperty(process, "arch", { value: "mips", configurable: true });
  process.env.SHRUTI_NODE_ADDON = "/nowhere/shruti-node.node";
  try {
    assert.throws(loadBinding, (error) => {
      assert.match(error.message, /no native addon loads on [a-z0-9]+-mips/);
      assert.match(error.message, /No prebuilt addon fits this platform; prebuilt: linux-x64-gnu/);
      assert.match(error.message, /\/nowhere\/shruti-node\.node/);
      assert.match(error.message, /@fhr-den\/symlab-shruti has the same API/);
      return true;
    });
  } finally {
    Object.defineProperty(process, "arch", { value: saved.arch, configurable: true });
    if (saved.addon === undefined) delete process.env.SHRUTI_NODE_ADDON;
    else process.env.SHRUTI_NODE_ADDON = saved.addon;
  }
});
