# Failure modes of shruti-core

What can go wrong around a dictation, what it does to the dictation, how the host sees it, and what the host must do.
Names are those of the code: `Answer`, `Refused`, `Ignored`, `Failure`, `Note`, `EventKind`, `NotHeardReason`,
`AnswerFault`, `PlacementFault` and `Wish`. Every step returns a `Step` with its `answer`, `events`, `wishes`, `live`,
`notes` and `failures`.

Rules that hold for every row:

- A refused command changes nothing. The same command may be sent again.
- A command sent twice counts once: the second answer is `Answer::AlreadyHad`.
- A failure of the world never stops a step: it is listed in `Step::failures` and the step completes.
- Every wish has a moment after which it is no longer awaited. When the core gives up on one it says
  `Wish::Forget(id)`; the host should drop that work, and any answer that still comes is ignored.
- The core notices time only through commands. Send `Command::Tick` with the current moment regularly (every 100 to
  500 ms is enough), or budgets and waits run out only at the next command.

## Sound

| Fault | Effect | How it shows | What the host must do |
|---|---|---|---|
| Frame lost, client keeps its sound (`keeps_sound: true`) | The frame after the hole is not taken | `Refused::Gap { expected }` for the frame after the hole | Send the part's sound again from `expected` |
| Frame lost, client keeps no sound | The part is heard without it | The later frame is `Answer::Taken`; the hole is in `Phrase::gaps` or `NotHeard::gaps` at its exact samples, once `part_wait_ms` has passed after the cut | Show the gap if it matters; nothing to resend |
| Frame duplicated | Counts once | `Answer::AlreadyHad` | Nothing |
| Frames swapped | Holes are filled when the later frame comes; nothing is lost | `Answer::Taken` for both | Nothing |
| Frame late, its part not heard yet | Fills its hole | `Answer::Taken` | Nothing |
| Frame late, its part already heard or committed | Not heard again | `Answer::AlreadyHad` | Nothing |
| Frame past the part's cut | Not taken | `Refused::PastCut` | Fix the client: the cut length is wrong, or the frame is |
| Frame with another start for its part, or overlapping an earlier part | Not taken | `Refused::Conflict { rule }` | Fix the client's numbering |
| Frame after stop, for a part the stop did not count | Not taken | `Refused::Stopping` | Nothing; the dictation is ending |
| Frame while paused | Not taken | `Refused::Paused` | Send `Command::Unpause` first |
| Part never arrives | Later parts wait for it, up to `part_wait_ms` after a later part is seen or stop counts it | `EventKind::Missing` with `from` and `to`, the samples where it would have been | Show the missing range; nothing to resend |
| Cut never arrives | The part stays open: it holds sound and keeps later parts from being committed | While running: nothing, until the part reaches `part_ms_max` (then the engine cuts it, see limits). On `Command::Pause` or `Command::Stop` the engine cuts it at what arrived: `Note::CutByEngine { part, length }`; while stopping, a part with no frame for `part_wait_ms` is cut too | Always send `Command::Cut` or `Command::Discard` for every part; send `Command::Stop` to end |
| Cut sent with another length than before | Not taken | `Refused::Conflict { rule: "one length per part" }` | Fix the client |

## Recognisers

| Fault | Effect | How it shows | What the host must do |
|---|---|---|---|
| Recogniser fails | The next recogniser in the order is asked | `Failure::HearingFailed { part, recogniser, why }`; a new `Wish::Hear` | Answer the new wish |
| Recogniser hangs | Given up at its answer budget; the next one is asked | `Failure::HearingTimedOut { part, recogniser }`, `Wish::Forget(id)`, a new `Wish::Hear` | Cancel the old request; answer the new wish |
| Answer in a foreign script | Refused; the next recogniser is asked | `Failure::AnswerRefused { why: AnswerFault::ForeignScript, .. }` | Check the recogniser's language setting |
| Answer floods: too long, too many words for the sound, control characters | Refused; the next recogniser is asked | `Failure::AnswerRefused` with `AnswerFault::TooLong`, `TooManyWords` or `ControlCharacters` | Check the recogniser |
| Answers flood: repeated, late or for unknown wishes | Change nothing | `Answer::Ignored(Ignored::LateAnswer)` or `Ignored::UnknownWish` | Nothing; stop sending them if you can |
| Answer of the wrong kind for its wish | Changes nothing; the wish is still awaited | `Answer::Ignored(Ignored::WrongKind)` | Fix the host's routing of answers |
| `PlaceAgain` with placement off in the settings | Changes nothing | `Answer::Ignored(Ignored::PlacementOff)` | Place yourself, or start with `placement: true` |
| `AddField` with a field the layout check refuses (an id already there, a bad name, too deep, a spoken name in a language not set) | Changes nothing | `Answer::Refused(Refused::BadField)` | `Dictation::check_field` lists every problem; fix the field |
| Every recogniser in the order was asked and failed, timed out or was refused | No phrase for the part; later parts go on. Each recogniser has a time budget of its own, so a slow one never uses up the next one's time | `EventKind::NotHeard` with `NotHeardReason::AllFailed`; `NoRecogniser` when no recogniser serves the language | Tell the person the part was not heard |
| Fallback recogniser wrote the text | The phrase counts, as provisional | `Phrase::doubt.provisional`; its items are `Certainty::ToConfirm` | Show the text as not settled |
| Confidence below `low_confidence_permille` | The phrase counts, marked low | `Phrase::doubt.low_confidence`; items `ToConfirm` | Show the text as not settled |
| Second hearing differs in a decisive word | The phrase counts; the disputed words wait in a question | `EventKind::Asked(Question)` with `QuestionKind::HeardDifferently` or `HeardOnce`, in the same step as `EventKind::Phrase` | Show the question; send `Command::Answer` with `Reply::Choose`, `Typed` or `Dismiss` |
| Second hearing differs in other words only | The first hearing stands | Nothing | Nothing |
| Second hearing set but did not come | The phrase counts, marked unchecked | `Phrase::doubt.unchecked`; items `ToConfirm` | Show the text as not settled |
| Reader of live words fails or hangs | No live words for that reading; final text is not affected | `Failure::LiveFailed { part }`; `Wish::Forget(id)` after `live_budget_ms` | Nothing |

## Placer

| Fault | Effect | How it shows | What the host must do |
|---|---|---|---|
| Placer fails | Nothing is placed by it; phrases are already written | `Failure::PlacementFailed { wish }` | Nothing; the next phrase or change asks again |
| Placer hangs | Given up at `place_budget_ms` | `Failure::PlacementFailed { wish }`, `Wish::Forget(id)` | Cancel the old request |
| Placement wrong in any item | Refused as a whole; nothing changes. The placer is asked once more, and the wish says why (`PlaceWish.refused`). After a second refusal the core puts every word no item holds "not placed" itself | `Failure::PlacementRefused { why }`, with `PlacementFault::UnknownField`, `BadRow`, `EmptySpan`, `SpanOutOfRange`, `SourceGone`, `WordTwice`, `SplitsDecisive`, `PersonsWords`, `UnknownItem`, `PersonsItem`, `KeptTwice`, `FormOutsideItem`, `RuleDoesNotApply` or `TooMany`; after the second refusal `EventKind::Placed` with "not placed" items, then `EventKind::LeftNotPlaced { why }` | Fix the placer; show the words not placed |
| A decisive word placed apart from the word after it ("no" \| "water", "12" \| "mm") | Refused as a whole, unless the decisive word stands in a field the layout declares to hold it alone, or ends a sentence (`.`, `?`, `!`, `;`, `:`, `।`, `॥`) | `PlacementFault::SplitsDecisive` | Keep the words in one item, or declare the field with `FieldDraft::alone` |
| An item holds or stands beside words of an open question | Taken; the item names the question and is shown to confirm until it is answered | `Item.disputes`, `Certainty::ToConfirm` | Show the question beside the item |
| Placement drops words | Taken; the dropped words are "not placed" | `EventKind::Placed`, and `Failure::WordsNotCovered { count }` | Show the words that are not placed |
| Placement wrong in meaning (right spans, wrong field) | Taken; the core cannot see it | `EventKind::Placed` | Let the person check and edit; an edited item is theirs |
| Placement stale: prepared before the person's last edit, undo or answer | Refused; a new placement is asked for | `Failure::PlacementRefused { why: PlacementFault::Stale }`, a new `Wish::Place` | Answer the new wish |
| The person edits while a placement is on its way | The edit counts; the placement in flight will be stale | `EventKind::Edited { items }`, later `PlacementFault::Stale` and a new `Wish::Place` | Send `Command::Edited` as soon as the person changes an item |

## Limits

Every limit is a setting in `LimitsDraft`, with its default and range in `defaults`.

| Limit reached | Effect | How it shows | What the host must do |
|---|---|---|---|
| `kept_sound_ms_max`: sound held, not yet heard | The frame is not taken | `Refused::OverLimit { limit: "kept_sound_ms_max" }` | Wait for parts to be heard, then send it again; or check that recognisers answer |
| `part_ms_max`: length of one part | The engine cuts the part at what arrived | `Refused::OverLimit { limit: "part_ms_max" }` and `Note::CutByEngine { part, length }` | Start a new part for the rest of the sound; cut parts sooner |
| `open_parts_max`: parts known, not yet committed | The frame or cut is not taken | `Refused::OverLimit { limit: "open_parts_max" }` | Wait until earlier parts are committed |
| `parts_max`: parts in one dictation | The frame or cut is not taken | `Refused::OverLimit { limit: "parts_max" }` | Stop and start a new dictation |
| `part_gaps_max`: holes in one part | The frame is not taken; a part with too many holes, or no sound at all, is not heard | `Refused::OverLimit { limit: "part_gaps_max" }`; `NotHeard` with `NotHeardReason::TooManyGaps` | Check the client's connection |
| `events_max`: events in one dictation | Commands of the person (language, focus, undo, answer, edit) are not taken | `Refused::OverLimit { limit: "events_max" }` | Stop and start a new dictation |
| `items_max`, `item_spans_max` | The placement is refused as a whole | `Failure::PlacementRefused { why: PlacementFault::TooMany }` | Fix the placer, or raise the limit |
| `questions_max` | Further disputes of later parts raise no question; the phrase is still written with its other doubt marks | Nothing more is asked | Keep the limit high enough for the dictation's length |
| `answer_chars_max` | The answer is refused | `AnswerFault::TooLong` | Check the recogniser |
| `words_per_second_max`, `words_extra_max`, `part_words_max` | The answer is refused | `AnswerFault::TooManyWords` | Check the recogniser |
| `parallel_hearings_max` | Further hearings wait their turn; nothing is refused | Fewer `Wish::Hear` at a time | Nothing |
| Answer budget of a recogniser | That recogniser is given up | `Failure::HearingTimedOut` | See "Recogniser hangs" |
| `part_budget_ms` | Once one answer is in hand, recognisers still awaited (a better one, or the second hearing) are given up | `Failure::HearingTimedOut`; the phrase comes from the answer in hand, `Doubt.unchecked` when the second hearing did not come | Nothing; the doubt is shown |
| `live_budget_ms` | That reading is given up | `Failure::LiveFailed` | Nothing |
| `place_budget_ms` | That placement is given up | `Failure::PlacementFailed` | See "Placer hangs" |
| `part_wait_ms` | Waiting for missing sound or a missing part ends | Gaps in `Phrase::gaps` or `NotHeard::gaps`; `EventKind::Missing` | See "Frame lost" and "Part never arrives" |

## Settings

| Fault | Effect | How it shows | What the host must do |
|---|---|---|---|
| Settings or layout out of range, inconsistent, duplicated or unknown | No dictation starts | `Settings::check` returns every `SettingsProblem` at once | Fix the settings |

## Crash and rebuild

The host keeps every event a step returns. After a crash it calls `Dictation::rebuild(events, now)`.

| Fault | Effect | How it shows | What the host must do |
|---|---|---|---|
| Crash, client keeps its sound | Committed parts stay committed and are never heard again. Sound not yet committed was lost with the process | `EventKind::Rebuilt { epoch }` and `Note::SendAgainFrom { part, offset }` | Send the sound again from that part and offset, with the same part numbers |
| Crash, client keeps no sound | As above, but the lost sound cannot come back | The same `Note::SendAgainFrom`; parts whose sound does not come are reported as `EventKind::Missing`, or with gaps | Go on with the next part, or stop; show the missing ranges |
| Answer to a wish made before the crash | Never taken: wish ids carry the rebuild's number | `Answer::Ignored(Ignored::UnknownWish)` | Answer the new wishes the rebuild makes |
| A cloud request that left before the crash | It may be made again; the text still counts once | A new `Wish::Hear` for the same part, with the same `request_key` | Send the key to a provider that takes one, so the repeat is not billed (`HttpRecogniser` sends it as `Idempotency-Key`) |
| Events damaged or out of order | No dictation is rebuilt | `Dictation::rebuild` returns `Err(InternalFault)` | Keep events as the steps gave them; report the rule |
| Events lost after the last journal write | The dictation is rebuilt as it was at that write | Fewer events than the client saw | Write events before answering the client |

## Internal fault

| Fault | Effect | How it shows | What the host must do |
|---|---|---|---|
| A rule of the core's own does not hold (a bug) | Nothing of that step is committed. The dictation goes back to its last good state and takes no more commands. Other dictations are not affected, and the program is not stopped | `Answer::Fault(InternalFault { rule })` for that step and every later one; `Dictation::fault()` | Tell the person the dictation ended; the text so far is in its events. Start a new dictation, and report the bug with the rule's name and, if you can, the commands that led to it (no real text) |
