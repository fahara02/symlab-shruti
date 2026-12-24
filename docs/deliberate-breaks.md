# Deliberate breaks

A test that never fails proves little. For each guarantee, the core was broken once on purpose, in a
throwaway copy on the build server, and the guarantee's attack file was run against it. Each change
below made the named test fail; the real source was never changed. Paths are under
`crates/shruti-core/src/`, tests under `crates/shruti-core/tests/guarantees/`.

| Guarantee | Change to the core | Caught by |
|---|---|---|
| 1 Nothing throws | `base/units.rs`: `SampleOffset::plus` adds without a check (`self.0 + count.0`) | `nothing_throws.rs`: `a_part_at_the_end_of_the_sound_clock_is_heard_without_a_fault`, and the fuzzer |
| 2 Always keeps working | `recognition/hearing.rs`: an ask is never given up when its time has come | `keeps_working.rs`: `a_recogniser_that_never_answers_is_given_up_at_its_budget_and_the_next_is_asked` (12 of 14 tests) |
| 3 Action faults don't halt | `dictation/stepper.rs`: failures are dropped instead of listed | `action_faults_dont_halt.rs`: `a_failing_recogniser_is_an_entry_in_the_failures_and_the_step_goes_on` (12 of 15) |
| 4 Atomic | `placement/validate.rs`: a placement keeps the items before a wrong one | `atomic.rs`: `a_placement_right_but_for_its_last_item_changes_nothing` |
| 5 Idempotent | `dictation/sound_commands.rs`: the part gate forgets committed parts | `idempotent.rs`: `a_committed_part_is_never_heard_again` |
| 6 One step at a time | `sound/store.rs`: a gap is reported from the part's start instead of the dictation's clock | `one_step_at_a_time.rs`: `a_frame_lost_in_the_middle_is_reported_at_its_exact_samples` |
| 7 Every word is accounted for | `placement/validate.rs`: a word placed twice is not noticed | `every_word_accounted.rs`: `a_placement_that_doubles_a_word_in_one_item_is_refused_and_changes_nothing` |
| 8 No word of its own | `placement/validate.rs`: the item's text turns "left" into "right" | `no_word_of_its_own.rs`: `item_text_is_the_heard_words_joined_by_one_space` |
| 9 The user's text is the user's | `placement/items.rs`: the person's items are diffed like the engine's | `users_text.rs`: `a_placement_that_leaves_the_persons_item_out_does_not_remove_it` |
| 10 Doubt is shown | `dictation/advance.rs`: the fallback mark is inverted | `doubt_is_shown.rs`: `text_of_the_fallback_is_provisional_and_shown_to_confirm` |
| 11 Bounded | `sound/store.rs`: the check of free blocks is skipped | `bounded.rs`: `a_frame_over_the_sound_limit_is_refused_changes_nothing_and_can_be_sent_again` |
| 12 Leaves nothing behind | `base/spoken.rs`: `Debug` of heard text prints the text | `leaves_nothing_behind.rs`: `heard_words_never_appear_in_the_debug_of_any_step` |
| 13 Same in, same out | `model/event.rs`: an event's moment is left out of its encoding | `same_in_same_out.rs`: `fixed_seeds_give_fixed_digests` |

The exact `sed` commands are at the end of each attack file, under "Deliberate break".

## Faults the attacks found in the core

Fourteen faults were found while the attack files were written, each fixed with its test left in place:
rebuilding a finished dictation broke it; a placement in flight at a crash was never asked again; a
journal that broke word accounting was accepted by the rebuild; undo left the words chosen in answer to
the phrase's questions on the page; `Debug` of the dictation, its board, the sound pool and live readings
printed heard words and samples; a decisive disagreement past the limit of questions left no mark;
pause or unpause after the end broke the dictation; a slower preferred recogniser was waited for past
the part budget; one recogniser could use up the time of the next; the events limit held only for the
person's commands; sound held could pass its limit by one block; every frame allocated; a part reopened
by late frames after a crash waited for ever; a new part's first frame was refused.
