# @fhr-den/symlab-shruti-node

The dictation state machine of [Symlab Shruti](https://github.com/fahara02/symlab-shruti) as a native Node.js addon,
built with [napi-rs](https://napi.rs). It runs in Node 22 or newer, Bun, Deno (with `npm:` specifiers) and Electron's
main process. It has the same API and the same TypeScript types as the WebAssembly package
[`@fhr-den/symlab-shruti`](https://www.npmjs.com/package/@fhr-den/symlab-shruti), over the same Rust engine, so
switching between them is one import:

```js
import { Dictation, checkSettings } from "@fhr-den/symlab-shruti-node"; // was "@fhr-den/symlab-shruti"
```

Commands go in, each with its moment; numbered events and wishes come out. JSON in, JSON out; sound as
`Int16Array`, read in place by the addon. Every shape is described in
[docs/javascript.md](https://github.com/fahara02/symlab-shruti/blob/main/docs/javascript.md) and declared in
`index.d.ts`.

**Not certified, not a medical device, no claim of compliance with any standard.**

## Which package to use

| | `@fhr-den/symlab-shruti` (WebAssembly) | `@fhr-den/symlab-shruti-node` (native) |
|---|---|---|
| Runs in | browsers, Node, Bun, Deno, workers, Electron's renderer | Node, Bun, Deno, Electron's main process |
| Platforms | any | linux-x64 and linux-arm64 (glibc), win32-x64, darwin-x64, darwin-arm64 |
| Install | one package, one `.wasm` file | the main package and, picked by npm, one platform package |
| Speed | fast | faster: native code, no copy of sound into WebAssembly memory |
| Same JSON for the same commands | yes | yes, byte for byte (tested) |

Use the WebAssembly package for web pages, for code that must run everywhere, and when one portable file matters
more than speed. Use the native package on a server or desktop host that drives many dictations, or long ones, where
every step and every board counts. Both wrap the crate `shruti-engine-json`; the parity test of this package drives
the same commands through both and compares the JSON at every step.

## Platforms

The addon comes prebuilt, one package per platform, listed as optional dependencies so that npm installs only the
one that fits:

| Platform | Package |
|---|---|
| Linux x86-64, glibc 2.17 or newer | `@fhr-den/symlab-shruti-node-linux-x64-gnu` |
| Linux arm64, glibc 2.17 or newer | `@fhr-den/symlab-shruti-node-linux-arm64-gnu` |
| Windows x86-64 | `@fhr-den/symlab-shruti-node-win32-x64-msvc` |
| macOS x86-64 | `@fhr-den/symlab-shruti-node-darwin-x64` |
| macOS arm64 | `@fhr-den/symlab-shruti-node-darwin-arm64` |

On any other platform (musl, FreeBSD, Windows on arm64), or when optional dependencies were left out
(`--omit=optional`), importing the package throws an `Error` that names the platform, each place it looked and why it
failed. Use the WebAssembly package there, or build the addon yourself (below) and point `SHRUTI_NODE_ADDON` at the
`.node` file.

## Example

```js
import { Dictation, checkSettings } from "@fhr-den/symlab-shruti-node";

const settings = {
  language: "en",
  languages: [{ code: "en", scripts: ["latin"] }],
  recognisers: [{ name: "local" }],
  layout: { fields: [{ id: "notes" }] },
};
console.assert(checkSettings(settings).length === 0);

const { dictation } = Dictation.start(settings, Date.now());
dictation.sound(Date.now(), 0, 0, 0, new Int16Array(16000));
const step = dictation.step(Date.now(), { kind: "cut", part: 0, partStart: 0, length: 16000 });
for (const wish of step.wishes) {
  if (wish.kind === "hear") {
    const pcm = dictation.wishSound(wish.id); // Int16Array for your recogniser
    dictation.step(Date.now(), { kind: "result", wish: wish.id, answer: { kind: "heard", text: "no water seen" } });
  }
}
dictation.free(); // gives the memory back now; otherwise it goes when the object is collected
```

## Building and testing

From the repository, with Rust and Node 22:

```sh
cd npm/shruti-node
npm install                 # the napi-rs command line
npm run build               # napi build --platform --release: shruti-node.<platform>.node here
npm test                    # its own tests, then npm/shruti's tests through this package
npm run bench               # native against WebAssembly (build npm/shruti first)
```

`dictation.js` and `index.d.ts` are copied from `npm/shruti` when the package is built or tested, so both packages
have one source for their API and types.
