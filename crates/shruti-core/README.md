# shruti-core

The engine itself: a dictation as a pure state machine.

Give it commands (sound, cuts, answers from recognisers and placers, the person's edits) and it gives back a
step: numbered events, wishes for the world outside, live words and notes. It has no clock, no threads, no
input or output and no dependencies, so the same commands always give the same steps, and a dictation can be
rebuilt exactly from its events.

It keeps every word, shows doubt instead of hiding it, writes no word nobody said, never touches the person's
own text, and stays within the limits you set.

## Use it

```toml
[dependencies]
shruti-core = "0.1"
```

The [tutorial](https://github.com/fahara02/symlab-shruti/blob/main/docs/tutorial.md) starts with a first dictation.

## Part of Symlab Shruti

Shruti turns speech into filled-in forms without putting words in anyone's mouth. The whole story, the
guarantees and a demo that runs in your browser: <https://github.com/fahara02/symlab-shruti>.

**Not certified, not a medical device, no claim of compliance with any standard.** Version 0.x: the interface may
still change between minor versions.

MIT licence.
