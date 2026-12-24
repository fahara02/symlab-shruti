# Known issues

Known limits and faults of each supported version, with their effect and a way around. An issue leaves this list when
the version that fixes it is released; the fix is in `CHANGELOG.md`.

## 0.1.x

### 1. No second hearing of the whole dictation after stop

**By design.** The core hears each part, and a second time when that is set, while the part's sound is still there. It
does not hear the whole dictation again after stop, because that would need all the sound kept, which guarantee 12
forbids.

- **Effect:** a mistake that only shows in the context of the whole dictation is not caught by a final pass.
- **Way around:** set `second_hearing: true`, so each part is heard a second time by the next recogniser. Differences in decisive words become questions while the part's
  sound is still held.

### 2. Rules of form cover whole numbers and units only

The named rules write spoken whole numbers as digits and unit words in their written form, by each language's
settings. Decimals ("point five"), fractions, dates, times and ordinals have no rule yet.

- **Effect:** such words stand in the text as heard.
- **Way around:** leave them as heard, or let the person edit the item; never let a model write them.

### 3. No cloud recogniser is included

`shruti-hear` defines what a recogniser is and checks any implementation with its contract suite, and
`shruti-native` runs local models. A cloud recogniser is the host's own adapter to `Recognise`.

- **Way around:** write the adapter, run `shruti_hear::contract` against it, and name it in the settings.

### 4. No journal decoder

Events have a canonical encoding (`Encoder`, `Encode`), but there is no decoder yet.

- **Effect:** encoded events cannot be read back. A rebuild after a crash needs the `Event` values themselves.
- **Way around:** keep the `Event` values (or your own serialisation of them) for `Dictation::rebuild`. Use the
  encoding to compare runs and to make digests.

### 5. A cloud request may be billed twice after a crash

A request that left before its answer was written down is made again after a rebuild. Wish ids carry the rebuild's
number, so the old answer is ignored and the text still counts once.

- **Effect:** the provider may bill the request twice.
- **Way around:** write events to the journal as soon as a step returns, and keep crashes rare. Where the provider takes
  a key that makes a request safe to repeat, the host can derive one from the dictation and the part.

### 6. Every step that changes the page counts all words

After each step with events, the core checks the word accounting over the whole dictation. One check is quick, but over
a long dictation the total grows with the square of its words.

- **Effect:** measured 72 ms for one placement at 200,000 words; ordinary dictations are far smaller.
- **Way around:** keep `parts_max` and `part_words_max` at sizes a person dictates. Counting only what a step touched
  is planned.

### 7. Settings print their word lists

`Debug` of settings shows the word lists, decisive words and equivalents of each language. Heard words and sound never
appear in `Debug`, but a vocabulary that is itself private would.

- **Way around:** do not log settings, or keep private terms out of the word lists.

### 8. A run of missing parts is reported part by part

Each part that never arrived gets its own `Missing` event, after its own wait. A stop can name at most
`open_parts_max` parts beyond the last committed one, which bounds these events.

- **Way around:** none needed; the host may join neighbouring `Missing` events when it shows them.
