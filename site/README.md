# Say your New Year wish: the Shruti lab

The demo page of Symlab Shruti, published with the documents on GitHub Pages. It opens on one form, a New Year card
with two lines (From, and My wish for the new year), and one button. The visitor presses Start, says their name,
pauses, and says their wish in their own words; the words write themselves onto the card. Symlab Ison captures 16 kHz
frames; a local speech model hears each part in the browser; the engine, `@fhr-den/symlab-shruti`, commits the
phrases in order and checks every placement of the words. A quiet `more` link opens the rest: a second hearing,
the slips, the readiness to sign, the engine's roll and how it works.

The promises show on the card: every word heard is on a line or listed under the card as a direction ("my name
is"); nothing is written that was not heard; words the engine is unsure of have an amber wavy underline.

Not certified; no claim of compliance with any standard.

## What runs where

| Piece | Where |
|---|---|
| Capture | `@fhr-den/symlab-ison` from npm; its worklet and worker are bundled into `_site/ison/`. |
| Parts | `src/sound/segmenter.js`: a part opens when a frame is clearly louder than the room (the quiet tenth of the last three seconds) and is cut after a pause. |
| Hearing | `src/hearing/`: sherpa-onnx's WebAssembly runtime in a worker, with Zipformer small (and optionally Moonshine tiny). The runtime and the models are fetched from their publishers at pinned URLs and checked by SHA-256 (`src/hearing/sources.js`, `docs/models.md`); nothing is copied into the site. |
| Engine | `npm/shruti` (`@fhr-den/symlab-shruti`), the core as WebAssembly. `src/engine.js` does its wishes. |
| Placing | `src/placer.js`: the card's placer. A part goes to the line that was lit when it began (the name while it is empty, then the wish, or the line the visitor tapped); "my name is" and "my wish is" move between lines and are shown as directions; "I wish" and "I hope" move to the wish and stay in it; a long first part with no name in it is a wish said first. It answers place wishes with spans only; the engine refuses what breaks a rule. |
| Without a microphone | two sample clips (`src/samples/`), **synthesized** offline with Piper by `tools/make-samples.sh` (no person recorded them), played into a live track so they take the microphone's path; or typing on the card, which goes through the same engine. |
| Starting sound | Ison's audio context is made inside the press of Start, at the device's own rate (Ison's worklet converts to 16 kHz), and the capture starts as soon as the microphone is allowed, before the model download: browsers (Firefox and Safari strictly) start audio only in answer to a press. Every failure (refused, blocked, busy or missing microphone, no AudioWorklet, a model that does not download) is said in plain words with what to do. |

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

- `hearing.test.mjs`: the worker loads the runtime and Zipformer, checks them, and hears the synthesized sample.
- `placer.test.mjs` (Node, no browser): the card's settings are valid, and names and wishes said in many ways land
  on the right line, every heard word once.
- `lab.test.mjs`: the first screen is the card and one button (desktop and phone); a synthesized voice played as
  Chromium's fake microphone (`--use-file-for-fake-audio-capture`, with no autoplay allowance) writes the name and the
  wish on the card; a refused microphone is said plainly and typing works; the Tom sample lands a greeting and an "I
  wish" correctly; a second hearing by Moonshine hears every part twice. Each test fails on any console error, and
  records every request: each must be a GET without body or query, of the page's own files or of one of the pinned
  publishers' files. That is what lets the page say that your sound stays in the browser.

Publishers' files are served to the tests from a local copy (`/w/target/site-test/fetched`), through Playwright's
routing, so they still appear in the record of requests.
