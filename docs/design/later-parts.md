# Later parts not held back by a late one (design, not built)

Status: design for 1.x, built after the 1.0 freeze. It is an option, off by default. Asked for as
the integrating team's request 12.

## What 0.1.0 does

Guarantee 6 ("one step at a time") makes the journal list parts in the order spoken. A part's
ending (`phrase`, `notHeard`, `discarded`, `missing`) becomes an event only once every earlier
part has one:

- `Stepper::commit_in_order` (`crates/shruti-core/src/dictation/commit.rs`) commits
  `durable.next_commit` and the parts after it, and stops at the first part still being heard
  (`work.hearings`). Parts heard after it wait in `work.done`.
- `Durable::apply` (`crates/shruti-core/src/dictation/durable.rs`) refuses an ending that is not
  for `next_commit` (rule `commit-in-spoken-order`). Replay checks the same rule.
- A part whose sound never came is named `missing` once later parts are known and
  `part_wait_ms` has passed. A part being heard is never named missing: it waits for its answer,
  its fallback or its `part_budget_ms`.

So with parts 0, 1 and 2, where 1 and 2 are answered and 0 is heard again and takes 10 s, no
`phrase` comes for 1 or 2 until 0 is answered or fails. The board holds no words of 1 or 2 in
that time, and no `place` wish is made for them.

What a page can already show while it waits:

- `readiness()` names the parts that are being heard (`beingHeard`) and the run of parts
  awaited (`awaited`), so the page knows which part holds the rest back.
- The page sent the `heard` answers for 1 and 2 itself, so it has their text. It can show that
  text greyed out after the board, with a gap marked for each part in `beingHeard`, and drop it
  once the `phrase` events for those parts arrive. Nothing of this is placed or kept until the
  core commits the parts.
- Live words (`step.live`) are read only while a part is still open (before its cut), so they do
  not cover this wait.

## The option: `later_parts_go_ahead` (draft name)

`SettingsDraft::later_parts_go_ahead: bool`, default `false`. With it off, every byte of the
journal stays as it is now.

With it on:

1. **A late part is named, and later parts go ahead.** When a part P is still being heard and a
   later part has an ending ready, the core emits `Held { part: P }` (a new event) and then the
   endings of the later parts that are ready, in spoken order. `Held` says the words of P will
   come later. It is not `Missing`: the sound is there and is being heard.
2. **The late answer goes to its place.** When P's ending comes later, it is emitted as usual
   (`Phrase`, `NotHeard`, `Discarded`). Its words go into the board at P's place in the spoken
   order. `Board::reading` already orders by part, so the reading puts them before the parts
   that went ahead. The core asks for a new placement (`place_needed`), and the placer gets the
   words in spoken order.
3. **An answer after a failure.** If P was ended `NotHeard` and an answer for P arrives before
   the wish's deadline, it is taken as today (the recogniser that answered last wins) only while
   P is held. Once `NotHeard` is in the journal, a later answer is ignored as now
   (`Ignored::NotAwaited`). The team asked for "the same for an answer that comes after a part
   was failed". That means: a part that failed with a fallback still running is `Held`, not
   `NotHeard`, until the fallback answers or runs out of time.

### How `Durable::apply` and replay change

- `next_commit` stays "the first part without an ending". A new set,
  `durable.ahead: BTreeSet<PartNo>`, holds the parts committed out of order. The rule
  `commit-in-spoken-order` becomes: an ending is for `next_commit`, or for a part after a held
  part that is not committed yet. A part's ending is accepted once only (new rule
  `one-ending-per-part`, checked against `ahead` and `next_commit`).
- `Held { part }` is accepted only when `part == next_commit` and the setting is on (new rule
  `held-only-when-allowed`). It adds `part` to `durable.held`.
- When the held part's ending is applied, `next_commit` moves past it and past every part in
  `ahead` that follows it without a hole. `last_end` grows by each part's end, in any order (it
  is a maximum already).
- `phrases: Vec<PartNo>` (the undo order) stays in the order spoken: a late phrase is inserted
  at its place, not pushed at the end, so "undo the last phrase" still undoes the last one
  spoken.
- Replay applies the same events in the same order, so the rebuilt state is the same. The
  simulator's deep check (`Durable::replay == durable`) covers it with no change.

### How guarantee 6 changes

From "phrases come in the order spoken" to "phrases come in the order spoken, except that a
part still being heard may be named `held` and come later; the board and every placement still
read the words in the order spoken". With the option off, guarantee 6 is word for word as now.

### Tests to add

- `one_step_at_a_time.rs`: with the option on, parts 0, 1 and 2, with 1 and 2 answered and 0
  answered 10 s later, give `Held{0}`, `Phrase{1}`, `Phrase{2}`, then `Phrase{0}`. The reading
  ends as 0, 1, 2 and a `place` wish follows the late phrase.
- The same with 0 failing and its fallback answering late, and with 0 timing out (`NotHeard`
  after `Held`).
- Undo after a late phrase undoes the last part spoken.
- The simulator draws the option per seed. Every guarantee file runs with it on and off.
- The board changes (`boardChanges`) mark the late part's phrase, so a page that keeps the
  board puts its words at their place.
