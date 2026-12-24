# shruti-bench

Which recogniser should you trust? Measure it.

Plays your recorded clips through each recogniser and reports wrong words, wrong decisive words (sides,
negations, numbers) on their own, dropped decisive words apart (a lost "not" is the worst mistake), speed and
failures, then suggests an order per language. The report holds counts and times, never sound or text.

## Use it

```sh
cargo install shruti-bench
shruti-bench clips.toml --json report.json
```

## Part of Symlab Shruti

Shruti turns speech into filled-in forms without putting words in anyone's mouth. The whole story, the
guarantees and a demo that runs in your browser: <https://github.com/fahara02/symlab-shruti>.

**Not certified, not a medical device, no claim of compliance with any standard.** Version 0.x: the interface may
still change between minor versions.

MIT licence.
