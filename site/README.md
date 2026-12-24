# The Tape Room: the Shruti lab

The demo page of Symlab Shruti, published with the documents on GitHub Pages. A person speaks into one of three forms
(a site inspection report, an order form with rows, a meeting note); Symlab Ison captures 16 kHz frames; a local speech
model hears each part in the browser; the engine, `@fhr-den/symlab-shruti`, commits the phrases in order and checks
every placement of the words.

Not certified, not a medical device, no claim of compliance with any standard.

## What runs where

| Piece | Where |
|---|---|
| Capture | `@fhr-den/symlab-ison` from npm; its worklet and worker are bundled into `_site/ison/`. |
| Parts | `src/sound/segmenter.js`: a part opens when a frame is clearly louder than the room and is cut after a pause. |
| Hearing | `src/hearing/`: sherpa-onnx's WebAssembly runtime in a worker, with Zipformer small (and optionally Moonshine tiny). The runtime and the models are fetched from their publishers at pinned URLs and checked by SHA-256 (`src/hearing/sources.js`, `docs/models.md`); nothing is copied into the site. |
| Engine | `npm/shruti` (`@fhr-den/symlab-shruti`), the core as WebAssembly. `src/engine.js` does its wishes. |
| Placing | `src/placer.js`: a small rule placer (headings, terms, cursor) that answers place wishes with spans only, until shruti-place's rules are in WebAssembly. The engine refuses what breaks a rule. |
| Without a microphone | prepared clips (LibriSpeech test recordings shipped with sherpa-onnx models, fetched and checked) played into a live track, so they take the microphone's path; or typed hearings, which show the question flow without a model. |

## Build

```sh
# the engine package first (see docs/javascript.md), then:
cd site
npm ci
npm run build       # _site/: the lab, plus site/docs/ when build-docs.mjs has written it
```

## Test

The browser tests run in headless Chromium with Playwright, which is installed per run and not listed in
`package.json`. On the build machine, `sh site/test/container.sh` installs Node, Playwright and Chromium under
`/w/target/site-test`, builds the engine package and the lab, and runs `test/*.test.mjs`:

- `hearing.test.mjs`: the worker loads the runtime and Zipformer, checks them, and hears a prepared clip.
- `lab.test.mjs`: a prepared clip reaches the form through Ison, the model and the engine; typed hearings that differ
  in a side become a question and the answer settles it; the order form fills rows and takes a number alone; a fake
  microphone is captured and heard. Each test fails on any console error, and records every request: each must be a
  GET without body or query, of the page's own files or of one of the pinned publishers' files. That is what lets the
  page say that your sound stays in the browser.

Publishers' files are served to the tests from a local copy (`/w/target/site-test/fetched`), through Playwright's
routing, so they still appear in the record of requests.
