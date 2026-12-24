# The guarantees

Thirteen guarantees: the six of every Symlab library, and seven more for speech. Each has its own attack file in
[`crates/shruti-core/tests/guarantees`](../crates/shruti-core/tests/guarantees) and is listed here because that file
passes.

| # | Guarantee | What it means | Attack file |
|---|---|---|---|
| 1 | **Nothing throws** | No command, answer, moment or setting can crash the engine; every failure is a typed answer. | [`nothing_throws.rs`](../crates/shruti-core/tests/guarantees/nothing_throws.rs): a fuzzer over every kind of command and answer |
| 2 | **Always keeps working** | After any fault the next part is heard normally. Every recogniser in the order gets time of its own; nothing waits for ever. | [`keeps_working.rs`](../crates/shruti-core/tests/guarantees/keeps_working.rs) |
| 3 | **Action faults don't halt** | A failing recogniser, placer or reader of live words is listed in the step's failures; the step completes, phrases still come. | [`action_faults_dont_halt.rs`](../crates/shruti-core/tests/guarantees/action_faults_dont_halt.rs) |
| 4 | **Atomic** | A phrase comes with its questions in one step; a placement changes all its items or none; a step that breaks a rule commits nothing. | [`atomic.rs`](../crates/shruti-core/tests/guarantees/atomic.rs) |
| 5 | **Idempotent** | A frame, cut, answer or stop sent twice counts once; a committed part is never heard again, also after a crash. | [`idempotent.rs`](../crates/shruti-core/tests/guarantees/idempotent.rs) |
| 6 | **One step at a time** | Phrases come in the order spoken, whatever order the answers come in; a gap is reported at its exact samples. | [`one_step_at_a_time.rs`](../crates/shruti-core/tests/guarantees/one_step_at_a_time.rs) |
| 7 | **Every word is accounted for** | Each heard word is in a field, not placed, in a question, the person's, withdrawn or replaced: exactly one. | [`every_word_accounted.rs`](../crates/shruti-core/tests/guarantees/every_word_accounted.rs) |
| 8 | **No word of its own** | Placed text is what was heard: a placer gives spans, the core builds the text. | [`no_word_of_its_own.rs`](../crates/shruti-core/tests/guarantees/no_word_of_its_own.rs) |
| 9 | **The user's text is the user's** | What the person changed is never changed, moved or removed by the engine; an outdated placement is refused. | [`users_text.rs`](../crates/shruti-core/tests/guarantees/users_text.rs) |
| 10 | **Doubt is shown** | Fallback, low-confidence, unchecked and disputed text is never shown as settled; a decisive disagreement becomes a question. | [`doubt_is_shown.rs`](../crates/shruti-core/tests/guarantees/doubt_is_shown.rs) |
| 11 | **Bounded** | Sound held, parts, events, items, questions and every wait have a limit; reaching one is a typed answer; a frame allocates nothing when no live words are read. | [`bounded.rs`](../crates/shruti-core/tests/guarantees/bounded.rs) |
| 12 | **Leaves nothing behind** | Sound is released once heard; heard words and sound never appear in `Debug` or errors. | [`leaves_nothing_behind.rs`](../crates/shruti-core/tests/guarantees/leaves_nothing_behind.rs) |
| 13 | **Same in, same out** | The same commands, moments and answers give the same bytes; the events alone rebuild the state. | [`same_in_same_out.rs`](../crates/shruti-core/tests/guarantees/same_in_same_out.rs) |

For each guarantee the core was also broken once on purpose, to show that its file notices:
[docs/deliberate-breaks.md](deliberate-breaks.md). Requirements are numbered in
[docs/requirements.md](requirements.md), and `cargo xtask trace` maps each one to its tests.

On top of the attack files, a simulator plays whole dictations from a seed: frames lost, doubled, swapped and late;
recognisers that fail, hang, answer twice, flood, or answer in a foreign script; placers that are wrong, fail or hang;
a person who edits, undoes and answers; crashes and rebuilds from the events. Every step of every run is checked:
words counted, order kept, the person's text untouched, doubt shown, memory within its limit, and the state rebuilt
from the events equal to the live one. Before release, one million seeded dictations ran this way: 3,501,945 parts, 2,060,900 phrases and
100,019,926 checked steps, with no broken check (561 s in a release build). A failing seed prints itself
and runs again alone with `SHRUTI_SEED`.

