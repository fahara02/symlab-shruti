# @fhr-den/symlab-shruti-maya

Maya, Symlab Shruti's seeded fault simulator. It runs the browser engine's scenarios
([docs/maya-scenarios.md](../../docs/maya-scenarios.md)) as seeded tests against a fake hub and against the real
`shruti-server`, and exits non-zero on any red result. Node.js built-ins only, no dependencies.

```sh
export SHRUTI_SERVER=/path/to/shruti-server     # for --hub real or both
npx @fhr-den/symlab-shruti-maya --hub both --profile fast
node bin/maya.js --scenario S5 --seed 42 --hub fake --json
node bin/maya.js --matrix
```

- `--scenario S5[,S6]`: only these (S1 to S15, S4h; matrix tests MN, MR, MD, MS, MF, MQ). Default: all.
- `--seed <n>`: the seed (default 1). A red result prints `seed=<n> scenario=<id>`: run that again.
- `--hub fake|real|both`: the real hub needs `SHRUTI_SERVER`; `both` runs the two side by side.
- `--profile fast|full`: `fast` scales long waits down (S5: expiry 5 s, offline 6 to 7 s); `full` or `MAYA_FULL=1`
  uses the lengths the scenarios name.
- `--jobs <n>`: scenarios at once per hub (CI uses 2).
- `--json`: every check of every run. `MAYA_TRACE=1`: each check as it is made.

What it runs, how the browser is emulated in Node.js (the engine's own page and worker modules, Web Locks,
IndexedDB, shared or dedicated workers, page hide and show, crash and hang), the common checks, what is emulated and
what still needs a real browser: [docs/maya.md](../../docs/maya.md).

The real hub's scenarios need Node.js 22 or newer (a global `WebSocket`); the fake hub's run on Node.js 20.

Licence: MIT.
