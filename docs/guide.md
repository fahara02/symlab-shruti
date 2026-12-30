# Guide

What Shruti is made of, what it promises, every setting, and the two things every host must get right: rebuilding
after a crash, and showing doubt. Read the [tutorial](tutorial.md) first if you have not run a dictation yet.

## How it fits together

Shruti is a speech engine as a pure state machine. Your program, the **host**, owns everything that touches the world:
the microphone, the clock, the recognisers, the network, the disk. The engine owns the rules: which sound arrived,
which words were heard, where they stand, what is still in doubt.

```text
 host                                   engine (shruti-core)
 ────                                   ────────────────────
 sound, cut, tick, answers ──command──► Dictation::step(moment, command)
                                          │
 does the wishes, shows the board ◄─step─┘ answer, events, wishes, live words, notes, failures
```

The same commands with the same moments give the same bytes, on every system. So a whole dictation, with every fault,
can be replayed from its commands, and a crashed one rebuilt from its events.

## Concepts

**Dictation.** One person speaking into one form, from start to stop. `Dictation::start(settings, moment)` begins it;
it is finished when `dictation.is_finished()` is true.

**Part.** A stretch of speech, usually ended by a pause. The host numbers parts from 0 in the order spoken and never
starts again, also after a reconnect. Each part ends exactly once, as a phrase, not heard, discarded or missing.

**Frame.** Sound of a part: mono 16-bit samples, with the part, the part's first sample on the dictation's clock
(`part_start`) and the frame's `offset` in the part. Frames may come in any order; a frame sent twice counts once.

**Cut.** `Command::Cut` says a part is complete and how many samples it has, so a lost last frame is noticed. After
the cut the part can be heard. `Command::Discard` drops a part that was no speech.

**Wish.** Work the engine needs done outside. `Wish::Hear` (hear a part with a given recogniser), `Wish::ReadLive`
(read the words of a part still being spoken), `Wish::Place` (say where the words go) and `Wish::Forget` (the engine
no longer waits for that wish; stop its work). Each wish has an id and an `until`: after that moment the engine goes on
without it. The host answers with `Command::Result { wish, answer }`.

**Step.** Everything one command caused: the `answer` to the command (`Taken`, `AlreadyHad`, `Ignored`, `Refused`, or
`Fault` for a bug), new `events`, new `wishes`, `live` words, `notes` for the client, the `failures` of the world met
on the way, and `next_deadline`.

**Event.** A numbered record of what happened, from 1, without holes. Events are the dictation: they alone rebuild its
state. They hold heard words, never sound. Live words and failures are not events.

**Phrase.** The final text of one part (`EventKind::Phrase`), committed in the order spoken, whatever order the
answers come in. It carries its recogniser, its confidence, its gaps and its doubt.

**Item.** A piece of placed text: a place (a field and row, or not placed), spans of heard words, the text the engine
built from them, a certainty, and the questions it waits on. A placer proposes items; the engine checks and keeps them.

**Form.** Heard words written another way by a named rule of the engine: `Rule::Number` writes "twelve" as "12",
`Rule::Unit` writes "millimetres" as "mm", each by the language's settings. A placer may ask for a rule on a span of
an item; the engine computes what the rule writes, and the item keeps the link to the words heard in `item.forms`.

**Owner.** Every item belongs to the engine or to the person. When the person changes an item, the host sends
`Command::Edited`, and from then on it is the person's: the engine never changes, moves or removes it again.

**Question.** What only the person can decide. When two hearings of a part differ in a decisive word (a side, a
negation, a number), the engine raises a question with both options. Its words wait in the question until the person
answers with `Command::Answer` and a `Reply`: choose an option, type their own text, or dismiss it.

**Doubt.** What keeps a phrase from being settled: written by a fallback recogniser (`provisional`), confidence under
the setting (`low_confidence`), the second hearing never came (`unchecked`), the hearings differ in a decisive word
(`disputed`), or a dispute could not be asked because the limit of questions was reached (`unasked`). An item holding
words in doubt is `Certainty::ToConfirm`.

**The board.** `dictation.board()`: every heard word with its state, every item, every open question. It is what a
placer reads and what a page shows.

**Next deadline.** `step.next_deadline` is the next moment something falls due by itself: a recogniser's time is up, a
wait for missing sound is over. The engine has no clock, so the host sends `Command::Tick` at that moment. An earlier
tick changes nothing; a missing one means the wait ends only at the next command.

A few more words you will meet:

- **Span.** A run of heard words by position: a source (a part, or an amendment made by an answer) and a `WordRange`
  whose end is not included.
- **Placer.** Whatever answers `Wish::Place`: your own code, `shruti_place::RulePlacer`, or a model's values anchored
  with `shruti_place::anchor`.
- **Decisive word.** A word whose change alters the meaning. Which words are decisive is a setting per language;
  numbers are decisive by default.
- **Not placed.** Words shown to the person but not written in a field. They are counted, never lost.

## The thirteen guarantees

Each guarantee has an attack file in
[`crates/shruti-core/tests/guarantees`](../crates/shruti-core/tests/guarantees). It is listed here because that file
passes.

1. **Nothing throws.** No command, answer, moment or setting can crash the engine. Every failure comes back as a typed
   answer.
2. **Always keeps working.** After any fault, the next part is heard normally. Every recogniser gets time of its own;
   nothing waits for ever.
3. **Action faults don't halt.** A recogniser, placer or reader of live words that fails is listed in the step's
   failures. The step completes, and phrases still come.
4. **Atomic.** A phrase comes with its questions in one step. A placement changes all its items or none. A step that
   would break a rule commits nothing.
5. **Idempotent.** A frame, cut, answer or stop sent twice counts once. A committed part is never heard again, also
   after a crash.
6. **One step at a time.** Phrases come in the order spoken, whatever order the answers come in. A gap is reported at
   its exact samples.
7. **Every word is accounted for.** Each heard word is in exactly one place: a field, not placed, a question, the
   person's, withdrawn, or replaced.
8. **No word of its own.** Placed text is what was heard. A placer gives spans; the engine builds the text.
9. **The user's text is the user's.** What the person changed is never changed, moved or removed by the engine. A
   placement prepared before the person's last change is refused.
10. **Doubt is shown.** Fallback, low-confidence, unchecked and disputed text is never shown as settled. A decisive
    disagreement becomes a question.
11. **Bounded.** Sound held, parts, events, items, questions and every wait have a limit. Reaching one is a typed
    answer.
12. **Leaves nothing behind.** Sound is released once heard. Heard words and sound never appear in `Debug` output or
    errors.
13. **Same in, same out.** The same commands, moments and answers give the same bytes. The events alone rebuild the
    state.

## What the guarantees do not check

The thirteen guarantees are about what the engine does with what it hears. They are not a check of what was heard.

- **A recogniser's own mistakes.** If a recogniser writes a "no" that was never spoken, or leaves one out, and no
  second hearing differs, the phrase is written as heard and the engine raises nothing. With one recogniser in noise we
  have seen exactly that. A second hearing from a different engine catches some such mistakes; nothing catches a
  mistake every hearing makes alike.
- **Which words matter.** Sides, negations and numbers are decisive only because the settings list them per language.
  A word missing from the list is compared like any other.
- **What a field means.** A field declared to hold a decisive word alone (a side, a number with its unit on the form,
  a yes or no) may take "no" apart from the word it negates. The engine cannot tell a negation from a side; only the
  host knows that the field is the yes or no for that very thing.
- **Where a placer puts words.** The engine checks that a placement uses heard words, keeps each word once, leaves
  the person's text alone and keeps decisive words whole. It cannot know whether "left" belongs in this field or that
  one.
- **The host's side.** Showing questions, doubt and words not placed is the host's job; the engine only makes sure
  they are there, in the board and in the events.

## Settings

You write a `SettingsDraft` and check it with `Settings::check(&draft)`. The check returns every problem at once, as a
list of `SettingsProblem`. A dictation starts only from checked settings, and they cannot change while it runs.

| Field of `SettingsDraft` | Default | What it does |
|---|---|---|
| `sample_rate_hz` | 16,000 | Samples per second of the sound, which is mono 16-bit PCM |
| `keeps_sound` | `false` | The client keeps its sound and sends a missing range again when asked. Without it, lost sound is reported as a gap |
| `language` | none | The code of the language the dictation starts in; one of `languages` |
| `languages` | none | Each language with its scripts, word list and decisive words (`LanguageDraft`) |
| `recognisers` | none | Recognisers in order of preference (`RecogniserDraft`); at least one |
| `layout` | no fields | The fields words can be placed in (`LayoutDraft`) |
| `limits` | the defaults below | Every limit (`LimitsDraft`) |
| `second_hearing` | `false` | Each part is heard a second time by the next recogniser, and a decisive difference becomes a question |
| `live_words` | `true` | Words are read while a part is still spoken |
| `placement` | `true` | Placements are asked for. Turn off when you have no placer; phrases are still written |
| `low_confidence_permille` | 0 | Confidence below which a phrase is low, in thousandths. 0: never |

**A language** (`LanguageDraft::new(code, scripts)`): `scripts` an answer may be written in; `words`, a word list sent
to recognisers only with parts of this language; `decisive` words, compared in lower case; `digits_are_decisive`
(true from `new`); `foreign_share_permille`, the share of letters from other scripts above which an answer is refused;
`phantoms`, phrases recognisers are known to write over silence or noise (an answer that is nothing but one of them is
refused); `number_words` (such as `("twelve", 12)`, `("hundred", 100)`), `number_joiners` (such as "and") and
`units` (such as `("millimetres", "mm")`), for the rules of form; and `equivalents`, groups of words that mean the same when two hearings are compared, such as `["18", "eighteen"]`. A
group may hold at most one decisive word, so "15" and "50" can never be made equal. `near_heading_permille` (300 from
`new`; 0 never asks) is how far a phrase said alone may be from a field's spoken name in this language and still be
put to the person as that heading misheard (see [Headings misheard](#headings-misheard)).

Newer language settings, each off by default: `trailing_commands`, fixed commands that also act at the end of a
phrase (below); `undo_last_sentence`, "scratch that" takes back only the last sentence of a part; and `digit_zero`,
the zero of the digits phrases are written in (`'০'`: every digit a recogniser writes, and the digits of the number
rule, in Bengali digits).

**What raises a question, and what does not.** Two hearings are compared word by word in each word's compared form
(`Language::compared_form`): lower case, without the punctuation around it, digits of every script as ASCII digits
("১২" is "12"), a letter Unicode writes in two ways in one way, no joiners, a number word as its value ("বারো" is
"12"), and a word of a group of `equivalents` as the group's first word. A word is decisive when it is listed, holds
a digit, or its compared form is that of a decisive word: list one spelling of a decisive word and put the others in
its group. This list for Bangla is tested as it stands (`same_word_other_spelling.rs`): `নেই` / `নাই`, `বাম` / `বাঁ`,
two ways of writing a letter, and `বারো` / `১২` / `12` raise no question; `আছে` / `নেই`, `ডান` / `বাম` and `বারো` /
`তেরো` do.

<!-- from: crates/shruti-core/tests/guarantees/same_word_other_spelling.rs -->
```rust
/// Bangla with its decisive words, the spellings that mean the same, and its number words.
fn bangla() -> LanguageDraft {
    let words = |list: &[&str]| {
        list.iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>()
    };
    let mut bangla = LanguageDraft::new("bn", &[Script::Bengali]);
    // Presence and absence, negation, sides. Digits are decisive too (`digits_are_decisive`).
    bangla.decisive = words(&["আছে", "নেই", "না", "নয়", "ডান", "বাম"]);
    // One word, two spellings: list one of them as decisive, the other follows it.
    bangla.equivalents = vec![words(&["নেই", "নাই"]), words(&["বাম", "বাঁ"])];
    // Number words compare as their digits. "নয়" (nine) is left out: it also means "not".
    let numbers = [
        ("এক", 1),
        ("দুই", 2),
        ("তিন", 3),
        ("চার", 4),
        ("পাঁচ", 5),
        ("ছয়", 6),
        ("সাত", 7),
        ("আট", 8),
        ("দশ", 10),
        ("এগারো", 11),
        ("বারো", 12),
        ("তেরো", 13),
        ("চোদ্দ", 14),
        ("পনেরো", 15),
        ("ষোলো", 16),
        ("সতেরো", 17),
        ("আঠারো", 18),
        ("উনিশ", 19),
        ("বিশ", 20),
    ];
    bangla.number_words = numbers
        .map(|(word, value)| (word.to_owned(), value))
        .to_vec();
    bangla
}
```

**A command at the end of a phrase.** "Twelve millimetres. Scratch that." heard as one part: with
`trailing_commands: vec![VoiceCommand::UndoLast]`, "scratch that" acts there when it is a sentence of its own or
follows a pause of 300 ms in the word times; elsewhere ("the scratch that was left") it stays words. Its own words are
withdrawn and it undoes its part (with `undo_last_sentence`, only the sentence before it). A command that moves the
cursor cannot act at the end: the words before it would be placed at the new cursor.

**Text the person typed.** When the person types on at the end of an item (or anywhere in it), send
`Command::Edited { items: vec![id] }` at once and keep the typed words with that item in your page: from then on the
item is the person's, and the engine never places a word in it, moves it or removes it. Show the items of a field in
spoken order (`board.items_in_spoken_order()`, or `spokenOrder` in the JSON board): each item stands by its first
heard word, so every later item stands after the person's item, behind the typed words, never inside or before them.
Words chosen in a late answer stand where they were said, so the order holds after the answer too. Typed text the
engine must know about is typed as an answer to a question (`Reply::Typed`).

**A recogniser** (`RecogniserDraft::new(name)`): `languages` it serves (empty: all), its own `answer_budget_ms`
(`None`: the default), `fallback`, which marks its text as provisional, and `shortest_ms` (0 to 10,000; 0: none),
the shortest part it is sent. A shorter part goes to the next recogniser in the order that takes it.

## Silence, short words and provisional answers

A recogniser that answers with empty text (or only spaces) heard nothing. The part ends at once: no other recogniser
is asked, neither the next in the order nor a second hearing, and answers still awaited are forgotten. A part shorter
than every recogniser of its language takes is not sent to any.

What that means depends on what the host heard. Its speech detector says so in the cut: `Command::Cut { voiced, .. }`
(`voiced` in JSON, `true` when left out, the safe side).

| The cut said | Empty answer | Too short for every recogniser |
|---|---|---|
| no voice (`voiced: false`) | silence: not heard, reason `Unvoiced` | silence: not heard, reason `Unvoiced` |
| a voice (`voiced: true`) | not heard, reason `EmptyAnswer` | not heard, reason `TooShort` |

Silence is no phrase. Its `NotHeard` event (reason `Unvoiced`) carries the part's first sample and length, so every
sample of the dictation is still accounted for, but it is not in `readiness().not_heard` and keeps nothing from being
ready: nothing was said there. A part without a voice is still sent to its recogniser (soft speech can fall under a
speech detector's threshold), but always with no word list (`HearWish::words` is empty and `HearWish::voiced` is
false): a word list on silence is how a recogniser comes to "hear" its terms there. A host may answer such a wish with
empty text without asking anyone (shruti-hear's `World::hear_unvoiced`, the hub's `hearUnvoiced = "skip"`). When a
recogniser does write words for a part without a voice, they are a phrase as any other, marked
`Phrase::from_unvoiced` (`fromUnvoiced: true` in JSON), so a host can show them as doubtful.

A spoken "no" lasts about a fifth of a second and can decide what a sentence means, so a part with a voice in it never
vanishes unseen: a `NotHeard` event with its first sample and length says "something was said here that nobody
understood", `readiness().not_heard` lists it (not ready to sign), and the history shows it.

A recogniser may also call its own answer provisional (`WishAnswer::Heard { provisional: true, .. }`, or
`HeardTimed`): the phrase is then provisional, as a fallback's is, and every item holding its words is shown "to
confirm", whatever the placer said.

**A layout** (`LayoutDraft { fields }`): `FieldDraft::plain(id)` for a field. A field with fields of its own is a group:
its fields repeat in rows, from 1. `FieldDraft::alone(id)` is a field that takes a decisive word by itself, such as a
side or a yes or no; only there may a decisive word stand apart from the word after it.

### Settings reference

<!-- settings:start (generated by site/build-docs.mjs from defaults.rs; do not edit) -->

35 limits, read from [`defaults.rs`](../crates/shruti-core/src/model/defaults.rs). A value
outside its range is a `SettingsProblem::OutOfRange` naming the setting. A "fixed" limit is not a setting: the
default is the limit.

| Setting | Default | Range | Where you set it | Why |
|---|---|---|---|---|
| `sample_rate_hz` | 16,000 Hz | 8,000 Hz to 48,000 Hz | `SettingsDraft::sample_rate_hz` | Samples per second. 16 kHz is what speech recognisers expect; 8 to 48 kHz are the rates of telephones and microphones. |
| `kept_sound_ms_max` | 60,000 ms | 1,000 ms to 600,000 ms | `limits.kept_sound_ms_max` | Sound one dictation may hold that is not yet heard. 60 s is 1.9 MB at 16 kHz, enough for several parts waiting on a slow recogniser; above it a frame is refused, not queued. |
| `part_ms_max` | 30,000 ms | 500 ms to 120,000 ms | `limits.part_ms_max` | The longest part. Recognisers take up to about 30 s; the client cuts long before. |
| `part_budget_ms` | 20,000 ms | 500 ms to 120,000 ms | `limits.part_budget_ms` | Time for all hearings of one part, from the moment it can be heard. 20 s leaves the local fallback room after a cloud recogniser gave up. |
| `answer_budget_ms` | 6,000 ms | 100 ms to 120,000 ms | `RecogniserDraft::answer_budget_ms` | Time one recogniser has to answer, when its settings name none. |
| `shortest_ms` | 0 ms | 0 ms to 10,000 ms | `RecogniserDraft::shortest_ms` | The shortest part a recogniser is sent, when its settings name one; 0 means none. A part shorter than every recogniser's shortest is not heard by any. Up to 10 s. |
| `part_wait_ms` | 1,500 ms | 0 ms to 60,000 ms | `limits.part_wait_ms` | How long missing frames or a missing part are waited for before the gap is reported. |
| `live_first_ms` | 1,200 ms | 100 ms to 30,000 ms | `limits.live_first_ms` | Sound before the first live words are read. |
| `live_every_ms` | 600 ms | 100 ms to 30,000 ms | `limits.live_every_ms` | New sound between two readings of live words. |
| `live_budget_ms` | 3,000 ms | 100 ms to 30,000 ms | `limits.live_budget_ms` | Time a reading of live words may take. |
| `place_budget_ms` | 12,000 ms | 100 ms to 120,000 ms | `limits.place_budget_ms` | Time a placement may take. |
| `open_parts_max` | 16 | 1 to 256 | `limits.open_parts_max` | Parts known and not yet committed. More are refused until earlier ones are done. |
| `parallel_hearings_max` | 6 | 1 to 32 | `limits.parallel_hearings_max` | Hearings of one dictation at the same time. |
| `parts_max` | 2,000 | 1 to 100,000 | `limits.parts_max` | Parts in one dictation. |
| `answer_chars_max` | 2,000 | 16 to 100,000 | `limits.answer_chars_max` | Code points in one answer. Longer answers are refused as hostile. |
| `words_per_second_max` | 10 | 1 to 100 | `limits.words_per_second_max` | Words per second of sound above which an answer is taken as broken. Fast dictation stays well below 6; the default leaves room for languages with short words, because an answer refused for this is a phrase lost when every recogniser hears it alike. |
| `words_extra_max` | 4 | 0 to 100 | `limits.words_extra_max` | Words allowed above the rate, so that a short part may hold a few quick words. |
| `repeats_max` | 4 | 2 to 100 | `limits.repeats_max` | Times one run of words may follow itself in an answer. Recognisers that loop write the same words again and again; people rarely say one thing more than four times in a row. |
| `part_words_max` | 400 | 1 to 4,000 | `limits.part_words_max` | Words in one part, whatever its length; bounds every comparison of two hearings. |
| `items_max` | 4,000 | 1 to 100,000 | `limits.items_max` | Items placed at once. |
| `item_spans_max` | 64 | 1 to 4,096 | `limits.item_spans_max` | Spans in one item. |
| `questions_max` | 256 | 0 to 10,000 | `limits.questions_max` | Questions in one dictation. |
| `fields_max` | 512 | not a setting | fixed: fields in the layout, groups and their fields included | Fields in a layout, groups and their fields included. |
| `name_chars_max` | 128 | not a setting | fixed: code points in a language code, recogniser name or field id | Code points in an id or a name given by the host. |
| `events_max` | 100,000 | 16 to 10,000,000 | `limits.events_max` | Events in one dictation. With the parts limit this bounds the journal. |
| `word_list_max` | 100 | not a setting | fixed: words in each of a language's `words`, `decisive` and `equivalents` | Words in one language's word list. Some cloud recognisers bill more above 100. |
| `correction_reach_phrases` | 5 | not a setting | fixed: phrases a spoken "change … to …" looks back over | Phrases, counted back from the last, in which "change <a> to <b>" looks for the words `a`. A person correcting by voice means what they just said; reaching further back would let a common word be changed in a phrase they no longer see. |
| `command_pause_ms` | 300 ms | not a setting | fixed: silence in the word times before a command at the end of a phrase | The silence in a phrase's word times before a command that makes it a command at the end of the phrase ("left window cracked ... scratch that"). Words of one breath stand closer than 300 ms; a pause a client cuts a part at is longer (often 600 ms and more). |
| `foreign_share_permille` | 300 ‰ | 0 ‰ to 1,000 ‰ | `LanguageDraft::foreign_share_permille` | Share of letters from scripts the language does not allow, above which an answer is refused. |
| `near_heading_permille` | 300 ‰ | 0 ‰ to 500 ‰ | `LanguageDraft::near_heading_permille` | How far a phrase said alone may be from a field's spoken name and still be asked about as that heading misheard: edits of letters per thousand letters of the longer of the two. 300 is measured: misheard headings ("sommery" for "summary", "note" for "notes") lie at 285 or below, ordinary short answers ("no", "none", "sorry", "left") at 400 or above; see the table in `recognition/heading.rs`. 0: never asked. Above 500, half the letters could differ. |
| `low_confidence_permille` | 0 ‰ | 0 ‰ to 1,000 ‰ | `SettingsDraft::low_confidence_permille` | Confidence below which a phrase is shown as low. 0: never. |
| `part_gaps_max` | 32 | 1 to 1,024 | `limits.part_gaps_max` | Gaps remembered in one part; a part with more is not heard. |
| `recognisers_max` | 16 | not a setting | fixed: recognisers in `SettingsDraft::recognisers` | Recognisers in the settings. |
| `languages_max` | 32 | not a setting | fixed: languages in `SettingsDraft::languages` | Languages in the settings. |
| `sound_block_ms` | 100 ms | 10 ms to 1,000 ms | `limits.sound_block_ms` | Length of one block of the sound store. Smaller blocks waste less room, larger ones cost less bookkeeping; 100 ms is 1600 samples at 16 kHz. |

Fields nest at most 2 deep: a group holds fields, and holds no groups.

The limits must also agree with each other (`SettingsProblem::Inconsistent` names the rule):

- `part_ms_max + sound_block_ms <= kept_sound_ms_max`
- `sound_block_ms <= part_ms_max`
- `events_max > open_parts_max * 2 + questions_max + 4`

<!-- settings:end -->

## Changes of form

A placer gives spans, never text, so placed text is what was heard. When a form should show "12 mm" for "twelve
millimetres", the placer names a **rule** of the engine for those words, and the engine writes them. The rules are
engine code with a name (`Rule::Number`, `Rule::Unit`), fed by the language's settings. A model may choose a rule; it
can never write the result. If a rule does not apply to its words ("left" is no number), the whole placement is
refused with `PlacementFault::RuleDoesNotApply`.

A `ProposedForm` names the item by its position in the proposal, the rule, and the span of heard words, which must lie
inside one of that item's spans.

<!-- compile: written_forms -->
```rust
//! A number and a unit written by the engine's rules, never by the placer.

use std::io::Write;

use shruti_core::{
    Certainty, Command, Dictation, FieldDraft, FieldId, Frame, LanguageDraft, LayoutDraft, PartNo,
    Place, Proposal, ProposedForm, ProposedItem, RecogniserDraft, Rule, SampleOffset, Samples,
    Script, Settings, SettingsDraft, Source, Span, Spoken, TimeMs, Wish, WishAnswer, WordRange,
};

type Failed = Box<dyn std::error::Error>;

/// English that knows a few number words and one unit.
fn settings() -> Result<Settings, Failed> {
    let mut english = LanguageDraft::new("en", &[Script::Latin]);
    english.number_words = vec![("twelve".to_owned(), 12), ("twenty".to_owned(), 20)];
    english.units = vec![("millimetres".to_owned(), "mm".to_owned())];
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![english],
        recognisers: vec![RecogniserDraft::new("my recogniser")],
        layout: LayoutDraft {
            fields: vec![FieldDraft::plain("notes")],
        },
        live_words: false,
        ..SettingsDraft::default()
    };
    Settings::check(&draft).map_err(|problems| format!("{problems:?}").into())
}

/// Words `start..end` of part 0.
fn words(start: u32, end: u32) -> Span {
    Span {
        source: Source::Part(PartNo(0)),
        words: WordRange { start, end },
    }
}

/// One item with all five words, and two rules: "twelve" as a number, "millimetres" as a unit.
fn proposal() -> Proposal {
    let item = ProposedItem {
        keep: None,
        place: Place::Field {
            field: FieldId("notes".to_owned()),
            row: 0,
        },
        certainty: Certainty::Certain,
        spans: vec![words(0, 5)],
    };
    let number = ProposedForm {
        item: 0,
        rule: Rule::Number,
        span: words(3, 4),
    };
    let unit = ProposedForm {
        item: 0,
        rule: Rule::Unit,
        span: words(4, 5),
    };
    Proposal {
        items: vec![item],
        forms: vec![number, unit],
    }
}

fn main() -> Result<(), Failed> {
    let (mut dictation, _) = Dictation::start(settings()?, TimeMs(0));
    let (part, part_start) = (PartNo(0), SampleOffset(0));
    let frame = Frame {
        part,
        part_start,
        offset: Samples(0),
        pcm: vec![1; 16_000],
    };
    dictation.step(TimeMs(1_000), &Command::Sound(frame));
    let cut = Command::Cut {
        part,
        part_start,
        length: Samples(16_000),
    };
    let mut wishes = dictation.step(TimeMs(1_000), &cut).wishes;
    while let Some(wish) = wishes.pop() {
        let (wish, answer) = match wish {
            Wish::Hear(hear) => {
                let text = Spoken::new("a crack of twelve millimetres".to_owned());
                let heard = WishAnswer::Heard {
                    text,
                    confidence: None,
                };
                (hear.id, heard)
            }
            Wish::Place(place) => (place.id, WishAnswer::Placed(proposal())),
            Wish::ReadLive(_) | Wish::Forget(_) => continue,
        };
        wishes.extend(dictation.step(TimeMs(1_500), &Command::Result { wish, answer }).wishes);
    }
    let mut out = std::io::stdout().lock();
    for item in dictation.board().items.iter() {
        writeln!(out, "text: {}", item.text.as_str())?;
        for form in &item.forms {
            let heard = form.span.words;
            let written = form.written.as_str();
            writeln!(out, "  {:?} wrote words {}..{} as {written}", form.rule, heard.start, heard.end)?;
        }
    }
    Ok(())
}
```

It prints:

<!-- output: written_forms -->
```text
text: a crack of 12 mm
  Number wrote words 3..4 as 12
  Unit wrote words 4..5 as mm
```

`RulePlacer` and `anchor` of `shruti-place` propose no forms yet; a placer of your own can.

## Drive a dictation

A host does five things, again and again:

1. **Send sound.** `Command::Sound(frame)` for each frame, and `Command::Cut` at the end of each part. Always end
   every part with a cut or a discard.
2. **Do the wishes.** Answer each `Wish::Hear`, `Wish::ReadLive` and `Wish::Place` with `Command::Result`. On
   `Wish::Forget(id)`, cancel that work; an answer that still comes is ignored.
3. **Keep time.** Send `Command::Tick` at `step.next_deadline`, or every 100 to 500 ms.
4. **Keep the events.** Store every event of every step, in order, before you tell the client it was taken.
5. **Show the board.** Items, questions, doubt and words not placed.

Then the person's commands: `Focus` (the cursor moved), `Edited` (they changed items), `Undo` (take a phrase out),
`Answer` (a reply to a question), `Language` (parts from now on are in another language), `Pause` and `Unpause`, and
finally `Stop { next_part }`.

Every answer, refusal and failure, with what the host must do about it, is in
[failure-modes.md](failure-modes.md).

### When the host changes its mind

A placement is asked for after each phrase and each change of the person. When the page changes for another reason
and nothing new was heard, ask yourself:

- **`Command::PlaceAgain`** (JSON `{ kind: "placeAgain" }`): a new `Wish::Place` now, or, when one is under way, once
  it is answered (asked twice meanwhile, still one). It is an event (`EventKind::PlaceAsked`), so the history shows
  it. With `placement: false` it is ignored, `Ignored::PlacementOff`.
- **`Command::AddField { field }`** (JSON `{ kind: "addField", field }`): a field, or a group with its fields, added
  at the end of the layout for the rest of the dictation, without a new start. It is checked as `Settings::check`
  checks a layout, with the fields already there; a field the check refuses is `Refused::BadField` and changes
  nothing, and `Dictation::check_field` (`dictation.checkField` in JavaScript) lists every problem first. Items keep
  their places; the event `EventKind::FieldAdded` holds the field, so a rebuild has the same layout; and a placement
  is asked for. Fields are only added, never removed or renamed: an item, a focus or a question may point at any
  field there was, and a layout that loses fields would leave them pointing at nothing.

## Rebuild after a crash

The events are the dictation. Keep them where a crash cannot reach (a journal on disk, a database), and after a crash
call `Dictation::rebuild(events, now)`. The rebuilt dictation:

- has every committed phrase, item, question and answer, exactly as before;
- never hears a committed part again;
- gives new wish ids (they carry the rebuild's number, the **epoch**), so an answer to a wish from before the crash is
  ignored, never taken for a new one;
- says in its first step where the client must resend sound: `Note::SendAgainFrom { part, offset }`;
- asks for a placement again, since one under way was lost.

The sound of parts not yet committed was lost with the process. If the client keeps its sound (`keeps_sound: true`),
it sends it again from the note's part and offset, with the same part numbers. If not, those parts are reported as
missing.

The program below runs one part to the end, sends a second part without its cut, "crashes", and rebuilds.

<!-- compile: rebuild_after_crash -->
```rust
//! A crash between two parts, and the rebuild from the events alone.

use std::io::Write;

use shruti_core::{
    Command, Dictation, Event, FieldDraft, Frame, LanguageDraft, LayoutDraft, PartNo,
    RecogniserDraft, SampleOffset, Samples, Script, Settings, SettingsDraft, Spoken, TimeMs, Wish,
    WishAnswer,
};

type Failed = Box<dyn std::error::Error>;

fn settings() -> Result<Settings, Failed> {
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![LanguageDraft::new("en", &[Script::Latin])],
        recognisers: vec![RecogniserDraft::new("my recogniser")],
        layout: LayoutDraft {
            fields: vec![FieldDraft::plain("notes")],
        },
        keeps_sound: true,
        live_words: false,
        placement: false,
        ..SettingsDraft::default()
    };
    Settings::check(&draft).map_err(|problems| format!("{problems:?}").into())
}

/// One second of sound for `part`, which starts at `start`.
fn frame(part: u32, start: u64) -> Command {
    Command::Sound(Frame {
        part: PartNo(part),
        part_start: SampleOffset(start),
        offset: Samples(0),
        pcm: vec![1; 16_000],
    })
}

/// Cuts `part` and hears it as `text`. Returns every event, for the journal.
fn cut_and_hear(dictation: &mut Dictation, part: u32, start: u64, at: TimeMs) -> Vec<Event> {
    let cut = Command::Cut {
        part: PartNo(part),
        part_start: SampleOffset(start),
        length: Samples(16_000),
    };
    let step = dictation.step(at, &cut);
    let mut journal = step.events;
    for wish in step.wishes {
        if let Wish::Hear(hear) = wish {
            let text = Spoken::new(format!("part {part} heard"));
            let answer = WishAnswer::Heard {
                text,
                confidence: None,
            };
            let result = dictation.step(at, &Command::Result { wish: hear.id, answer });
            journal.extend(result.events);
        }
    }
    journal
}
```

The host keeps every event in its journal. In a real host the journal is a file or a table, written before the client
is told; here it is a vector.

<!-- compile: rebuild_after_crash -->
```rust
fn main() -> Result<(), Failed> {
    let mut out = std::io::stdout().lock();
    let (mut dictation, started) = Dictation::start(settings()?, TimeMs(0));
    let mut journal = started.events;
    journal.extend(dictation.step(TimeMs(1_000), &frame(0, 0)).events);
    journal.extend(cut_and_hear(&mut dictation, 0, 0, TimeMs(1_000)));
    journal.extend(dictation.step(TimeMs(2_000), &frame(1, 16_000)).events);
    drop(dictation); // the crash: part 1 was sent, but never cut or heard

    let rebuilt = Dictation::rebuild(journal, TimeMs(9_000));
    let (mut dictation, step) = rebuilt.map_err(|fault| format!("{fault:?}"))?;
    writeln!(out, "phrases kept: {}", dictation.durable().phrases.len())?;
    for note in &step.notes {
        writeln!(out, "note: {note:?}")?;
    }
    dictation.step(TimeMs(9_100), &frame(1, 16_000));
    cut_and_hear(&mut dictation, 1, 16_000, TimeMs(9_100));
    let stop = Command::Stop {
        next_part: PartNo(2),
    };
    dictation.step(TimeMs(9_200), &stop);
    writeln!(out, "phrases now: {}", dictation.durable().phrases.len())?;
    writeln!(out, "finished: {}", dictation.is_finished())?;
    Ok(())
}
```

It prints:

<!-- output: rebuild_after_crash -->
```text
phrases kept: 1
note: SendAgainFrom { part: PartNo(1), offset: Samples(0) }
phrases now: 2
finished: true
```

If the journal itself is damaged (events missing, out of order, or breaking a rule), `rebuild` returns
`Err(InternalFault)` and no dictation is made. Keep events exactly as the steps gave them.

`Dictation::events_after(seq)` gives the events after a number: use it to send a client what it missed after a lost
connection.

## Show questions and doubt

Every question, of any kind, has the same fields: `Question::text()` (option 0, the words to show) and `options`.
A host may ignore an event or wish kind it does not know, never a question: show it by its text and options.

The engine makes sure doubt is there; showing it is the host's job. A page that shows Shruti's words should:

- **Show items to confirm differently.** An item with `certainty: Certainty::ToConfirm` is not settled. Mark it (an
  outline, a colour, an icon with a text label) until the person confirms or edits it.
- **Show every open question.** `board.questions` holds them. Each has a `kind` (`HeardDifferently` or `HeardOnce`),
  the `part`, the `words` it holds, and `options`: option 0 is the phrase as written, option 1 what the second hearing
  wrote. Let the person choose, type, or dismiss, and send `Command::Answer`.
- **Link items to their questions.** `item.disputes` names the open questions whose words the item holds or stands
  beside. Show them together.
- **Show words not placed.** Items with `Place::NotPlaced` hold heard words that are in no field. Show them near the
  form, so nothing is lost.
- **Show what was not heard.** `EventKind::NotHeard`, `EventKind::Missing` and the `gaps` of a phrase say where sound
  or words are missing, at their exact samples.
- **Send the person's edits.** When the person changes an item, send `Command::Edited` with its id at once. A
  placement already on its way is then refused as stale, and a new one is asked for.

The program below hears one part twice. The two recognisers differ in a side, so the engine asks. The page shows the
item to confirm and the question; the person chooses option 1.

<!-- compile: questions_and_doubt -->
```rust
//! Two hearings that differ in a side: the question, the doubt, and the answer.

use std::io::Write;

use shruti_core::{
    Certainty, Command, Dictation, EventKind, FieldDraft, Frame, LanguageDraft, LayoutDraft,
    PartNo, Place, RecogniserDraft, RecogniserNo, Reply, SampleOffset, Samples, Script, Settings,
    SettingsDraft, Spoken, TimeMs, Wish, WishAnswer,
};
use shruti_place::{Description, DescriptionDraft, FieldDescription, RulePlacer};

type Failed = Box<dyn std::error::Error>;

/// Two recognisers and a second hearing; sides are decisive.
fn settings() -> Result<Settings, Failed> {
    let mut english = LanguageDraft::new("en", &[Script::Latin]);
    english.decisive = ["left", "right", "no", "not"].map(str::to_owned).to_vec();
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![english],
        recognisers: vec![RecogniserDraft::new("first"), RecogniserDraft::new("second")],
        layout: LayoutDraft {
            fields: vec![FieldDraft::plain("notes")],
        },
        second_hearing: true,
        live_words: false,
        ..SettingsDraft::default()
    };
    Settings::check(&draft).map_err(|problems| format!("{problems:?}").into())
}

/// Every sentence about a door goes to "notes".
fn placer(settings: &Settings) -> Result<RulePlacer, Failed> {
    let draft = DescriptionDraft {
        fields: vec![FieldDescription {
            id: "notes".to_owned(),
            title: "Notes".to_owned(),
            other_names: Vec::new(),
            terms: vec!["door".to_owned()],
        }],
    };
    let description =
        Description::check(&draft, settings).map_err(|problems| format!("{problems:?}"))?;
    Ok(RulePlacer::new(description))
}
```

The host answers wishes until none are left. The first recogniser hears "left", the second "right". It also reports
the doubt of each phrase as it comes:

<!-- compile: questions_and_doubt -->
```rust
/// Answers every wish until none are left, and reports each phrase's doubt.
fn settle(
    dictation: &mut Dictation,
    placer: &RulePlacer,
    mut wishes: Vec<Wish>,
    out: &mut impl Write,
) -> Result<(), Failed> {
    while let Some(wish) = wishes.pop() {
        let (wish, answer) = match wish {
            Wish::Hear(hear) => {
                let side = if hear.recogniser == RecogniserNo(0) { "left" } else { "right" };
                let text = Spoken::new(format!("the {side} door is open."));
                let heard = WishAnswer::Heard {
                    text,
                    confidence: None,
                };
                (hear.id, heard)
            }
            Wish::Place(place) => (place.id, WishAnswer::Placed(placer.propose(dictation))),
            Wish::ReadLive(_) | Wish::Forget(_) => continue,
        };
        let step = dictation.step(TimeMs(2_000), &Command::Result { wish, answer });
        for event in &step.events {
            if let EventKind::Phrase(phrase) = &event.kind {
                writeln!(out, "phrase settled: {}", phrase.doubt.is_settled())?;
                writeln!(out, "phrase disputed: {}", phrase.doubt.disputed)?;
            }
        }
        wishes.extend(step.wishes);
    }
    Ok(())
}
```

What a page shows, here as lines of text:

<!-- compile: questions_and_doubt -->
```rust
/// What a page shows: every item with its certainty, then every open question.
fn show(dictation: &Dictation, out: &mut impl Write) -> Result<(), Failed> {
    let board = dictation.board();
    for item in board.items.iter() {
        let place = match &item.place {
            Place::Field { field, .. } => field.0.as_str(),
            Place::NotPlaced => "(not placed)",
        };
        let mark = match item.certainty {
            Certainty::Certain => "",
            Certainty::ToConfirm => "  [to confirm]",
        };
        writeln!(out, "{place}: {}{mark}", item.text.as_str())?;
        for question in &item.disputes {
            writeln!(out, "  waits on question {}", question.0)?;
        }
    }
    for question in board.questions.values() {
        let options: Vec<&str> = question.options.iter().map(Spoken::as_str).collect();
        writeln!(out, "question {} ({:?}): {options:?}", question.id.0, question.kind)?;
    }
    Ok(())
}
```

And the run: speak, show, answer, show again.

<!-- compile: questions_and_doubt -->
```rust
fn main() -> Result<(), Failed> {
    let mut out = std::io::stdout().lock();
    let settings = settings()?;
    let placer = placer(&settings)?;
    let (mut dictation, _) = Dictation::start(settings, TimeMs(0));
    let (part, part_start) = (PartNo(0), SampleOffset(0));
    let frame = Frame {
        part,
        part_start,
        offset: Samples(0),
        pcm: vec![1; 16_000],
    };
    dictation.step(TimeMs(1_000), &Command::Sound(frame));
    let cut = Command::Cut {
        part,
        part_start,
        length: Samples(16_000),
    };
    let wishes = dictation.step(TimeMs(1_000), &cut).wishes;
    settle(&mut dictation, &placer, wishes, &mut out)?;
    show(&dictation, &mut out)?;

    let question = dictation.board().questions.keys().next().copied();
    let question = question.ok_or("no question was asked")?;
    let reply = Command::Answer {
        question,
        reply: Reply::Choose(1),
    };
    let wishes = dictation.step(TimeMs(3_000), &reply).wishes;
    settle(&mut dictation, &placer, wishes, &mut out)?;
    writeln!(out, "after the answer:")?;
    show(&dictation, &mut out)?;
    Ok(())
}
```

It prints:

<!-- output: questions_and_doubt -->
```text
phrase settled: false
phrase disputed: true
notes: the left door is open.  [to confirm]
  waits on question 0
question 0 (HeardDifferently): ["left", "right"]
after the answer:
notes: the right door is open.
```

The phrase is written as the first recogniser heard it, marked disputed. Until the person answers, the item is to
confirm and names its question. The answer replaces the disputed word with
the chosen one, keeping its place in the phrase. Its words are still heard words: option 1 is what the second
recogniser wrote, so guarantee 8 holds.

## Corrections by voice

Two kinds of spoken command live in a language's settings. **Fixed phrases** are commands when said as a phrase of
their own: `commands: vec![("scratch that".into(), VoiceCommand::UndoLast), ("next row".into(),
VoiceCommand::NextRow)]`. **Patterns** take heard words: a `CommandPattern { command, prefix, middle }`.

| Said | Setting | What happens |
|---|---|---|
| "scratch that" | fixed, `UndoLast` | The phrase before and the command itself are taken out, as if never said. |
| "next row" | fixed, `NextRow` | The cursor moves to the next row of its group. |
| "no, right" | pattern `CorrectLast`, prefix "no" | The one decisive word of the phrase before becomes the heard word, which must itself be decisive. |
| "change twelve to fifteen" | pattern `Change`, prefix "change", middle "to" | The heard "twelve", found once in the newest of the last five phrases that holds it, becomes the heard "fifteen". |
| "go to notes" | pattern `GoTo`, prefix "go to" | The cursor moves to the field the language names "notes" (`FieldDraft.names`). |
| "next field", "previous field" | fixed, `NextField`, `PreviousField` | The cursor moves to the next or previous field of the layout that takes words; with no cursor, "next field" goes to the first. |
| "stop dictation" | fixed, `StopDictation` | A `Spoken` event the host acts on by sending `Command::Stop`; the core does not stop by itself. |
| "new line", "new paragraph", "full stop" | fixed, `NewLine`, `NewParagraph`, `FullStop` | Text commands: the words stay and are placed; the item holding all of them shows a line break (`\n`), an empty line (`\n\n`) or a full stop joined to the word before, as a form (`Rule::NewLine`, `Rule::NewParagraph`, `Rule::FullStop`) whose source is the words said. |

Several phrases may name one command (`("full stop", FullStop)` and `("period", FullStop)`). A phrase is compared in
normal form: marks that combine with a letter (vowel signs, hasanta, nukta) count as letters, and a closing full stop
or danda (`।`, `॥`) is punctuation, so `("মুছে দাও", UndoLast)` matches "মুছে দাও", "মুছে দাও।" and "মুছে দাও ।".

A phrase is a command only when all of it fits, so "no crack seen" stays words: "no" is followed by more than one
word. A correction is made of heard words, keeps the place of the word it replaces, and is an event of its own,
`Corrected`; the replaced word is marked replaced and still counted. A command that cannot act (no such field, no
row) stays as words, shown, never dropped; a change that cannot be carried out for certain also says why (below). A
correction the two hearings heard differently is not obeyed: the question is asked as usual. The command's own
words end withdrawn, like "scratch that".

### Changes not carried out

A spoken change ("scratch that", "no, right", "change left to right") is carried out only when what it means is
certain. When it is not, an event `NotCarriedOut` says why, by one reason of a closed list (`NotCarriedOut`), the
command's words stay as words, to be placed like any other, and the board lists the change (`Board::unmade`, JSON
`changesNotMade`) until its phrase is undone. Show the person the reason: nothing was guessed, and nothing vanished.

**Never past a part not heard.** Parts 0, 1, 2: "Crack in the left window." / part 1 not heard / "No, right." What
part 2 means may be in part 1, so "no, right", "change left to right" and "scratch that" all come back as
`TargetUnknown { missing_part: PartNo(1) }`, and wait. If the text of part 1 comes later (heard again by the host, or
typed for it), send it:

<!-- sketch -->
```rust
dictation.step(now, &Command::LateText { part: PartNo(1), text: Spoken::new("Crack in the left window.".into()) });
```

Its words become part 1's phrase, and the waiting change is carried out on part 1 in the same step, by events (a
`LateText`, then `Spoken` and `Corrected` or `Undone`), so a replay of the journal gives the same result. If the change
is still uncertain on part 1, a new `NotCarriedOut` says why and it waits no more. 0.1.0 changed part 0.

**Uncertain changes.** Each of these keeps its words and says why:

| Before | Said | Reason |
|---|---|---|
| nothing, or "A wooden door." | "No, right." | `NoTarget` |
| "Left window and right door." | "No, right." | `SeveralTargets` (which side was meant?) |
| "Left window and left door." | "Change left to right." | `SeveralTargets` |
| "Right window." | "No, right." | `AlreadyThatValue` |
| "A left-to-right crack." | "No, right." | `HiddenInLongerWord { word: "left-to-right" }` |
| "বাম জানালা আর ডান দরজা।" | "না, ডান।" | `SeveralTargets` |
| "ডান জানালা।" | "না, ডান।" | `AlreadyThatValue` |
| "বামপাশে ফাটল।" | "না, ডান।" | `HiddenInLongerWord { word: "বামপাশে" }` |

"No, right." after "Crack in the left window." (one decisive word, another value) is carried out.

**A change of a decisive word is confirmed.** A carried-out change that replaces or brings a decisive word ("Crack in
the left window." / "No, right.") is never written as settled: the items holding the new words are shown to confirm,
and `Board::changed_readings()` gives both readings, `ChangedReading { now: "right.", was: "left", .. }`, so the page
shows "Crack in the right window." with "right (was left)". The person confirms as with any item to confirm (an
`Edited` makes it theirs). A change of other words ("change window to door") needs no mark.

**The person's words.** A change that means words of an item the person edited ("Crack in the left window." placed,
edited, then "No, right.") comes back as `BelongsToPerson { item: Some(id) }`; text the person typed in answer to a
question gives `item: None`; words a question waits on give `WaitsOnQuestion`. Only that change is refused: its words
stay, and the next placement is taken as usual. A placement is still taken or refused as a whole (guarantee 4): a
placer that claims a word of an edited item has its whole placement refused (`PersonsWords`), as in 0.1.0.

**Decisive words hidden in longer words.** A recogniser may write a side or a negation inside a longer word; a change
near one could mean a part of it. List such words per language in `hidden_decisive` (JSON `hiddenDecisive`, default
none). The lists tested in `spoken_changes.rs`:

| Language | `hidden_decisive` |
|---|---|
| English | `"left-to-right"`, `"rightward"`, `"leftward"` |
| Bangla | `"ডানদিকটা"` (the right side), `"বামপাশে"` (on the left side) |

Without the list, such a word is no decisive word, and "No, left." after "The rightward frame is loose." says
`NoTarget`.

**Agreement is no change.** "No, that's right." agrees. A language's `agreements` (JSON `agreements`) lists its phrases
of agreement; left out (`None`), English has "that's right", "that is right" and "correct", other languages none. A
typographic apostrophe counts as a plain one. Set `Some(vec![])` to have none at all; for Bangla, for example,
`Some(vec!["ঠিক আছে".into()])`.

## One sentence or two

Two runs of words meet in two places: words the person typed and words said after them, and two parts the
recogniser cut apart where the speaker paused mid-sentence. Written as one sentence when they are two, the second is
carried into the first's field, or stands under the first's "no": typed "No crack", said "small chip in the left
pane", reads as a denied chip. Written as two when they are one, a sentence breaks ("There is no." "Crack."). Two
written as two is never wrong in what it says, so the rule joins only where the first cannot end, or the second
cannot begin.

**Typed, then said.** Show the said words after the person's item with what `language.after_typed(typed, said)`
gives in `between`: a space (one sentence), the language's stop and a space (two; a stop of the rule, not a heard
word), or `None`: put the said words in an item of their own, and show them "to confirm" when `joint.join` is
`Join::Unsure`. The engine never changes the typed words (guarantee 9). **Two parts.** The rule placer
(`shruti-place`) asks `language.joint(left, right, cased, paused)` where a part ends: a part that goes on is routed
with the sentence before it, and two sentences in one field are two items, never one.

The rule is one algorithm for every language, read from the language's grammar (`LanguageDraft::grammar`), never
from words in code: the closed word classes by their [Universal Dependencies](https://universaldependencies.org/u/pos/)
tags, and the side heads stand on. Its decision table:

| The left ends on | The right | Decision | Why |
|---|---|---|---|
| anything | is a spoken command, or a yes or no and a comma ("No, right") | two | a command never joins |
| DET, ADP, CCONJ, SCONJ; in a head-initial language AUX or the negator; in a head-final one a word with a case ending | anything else | one | these need what follows; a stop written after one is not believed ("There is no. Crack.") |
| a yes or no (INTJ) after a label (`:`, `-`, `?`), or after a word that does not govern it | anything | two | an answer closes ("Paid? No", "Earlier repair no") |
| a word that needs a head (a side said before its noun) | starts with one open-class word before a closed-class word or the end | one | that word is the head ("the right lower" + "pane is seen") |
| a word that is a determiner and a pronoun | is open-class words only | one | "en la" + "ventana" |
| a one-word phrase after DET, the negator or NUM | is one open-class word | one | "No visible" + "Crack." |
| ADP, DET and one word: an object that may lack its head (head-initial) | starts with one open-class word before a closed-class word or the end | unsure (`OpenObject`); one with word times and no pause, two with a pause | "on the north" + "Wall is wet." reads like "on the floor" + "Window is cracked."; a new noun phrase ("The wall", "Small crack") is two |
| a genitive and one word without a case ending (head-final) | starts with a case-marked word, or one whose ending may mark a case or a verb | unsure (`OpenGenitive`); word times decide as above | "ঘরের উত্তর" + "কোণায় ফাটল আছে" |
| anything that can end | starts with ADP or CCONJ and has no clause of its own, starts with AUX (head-initial) or AUX or the negator (head-final), or is a number and units alone | one | "Crack" + "of the left window"; "The crack measures" + "12 mm." |
| anything that can end | has a small first letter, its first word can be a head, no word that opens a sentence, and no statement of its own, in a text that shows case | one | case is evidence only where the recogniser writes capitals |
| anything else | | two | |

A clause of its own is a subject and an auxiliary after it (head-initial), or a clause that ends on an auxiliary or
the negator after a noun (head-final); a statement of its own is a clause, or a noun phrase and an adposition phrase.
A capital in the middle of a text that shows case is a name, in no class ("Type A"). Word times only add doubt: where a
join rests on weak evidence (a head, a one-word phrase, a small letter) and the speaker paused at least
`JOIN_PAUSE_MS` (700 ms), the two are kept apart and `Join::Unsure`; without word times the words decide alone.

**The data.** `GrammarDraft { head, words: [(WordClass, words)], case_endings, genitive_endings, ambiguous_endings, stop }`. Data for English, Bangla and
Spanish ships in the core and is used when the field is empty (`GrammarDraft::shipped(code)` to start from); any
other language works by adding its data, never code, and a language with none never joins on its words. The lists
are the closed classes as the UD guidelines tag them, after the English EWT, Bengali BRU and Spanish AnCora
treebanks (CC BY-SA 4.0; word lists drawn from them may be used under that licence). Where they differ from a plain
reading of the tags: English possessive pronouns are determiners too (they open a noun phrase); English ADP leaves
out the verb particles that end a clause ("out", "up", "off", "down", "over", "away", "back"); Bangla copulas and the
verbs of being are AUX; Bangla's locative and objective endings (য়, তে, কে) are case endings, and a vowel sign and র its genitive
endings; the locative -এ written as the vowel sign ে is an ambiguous ending, because verbs end in it too: it
never proves a case, and after an open genitive it makes the joint unsure rather than two; words that need a head
are the sides and positions said before a noun (none in Spanish, where they follow it).

Known limits: a side used as a noun at a part's end ("a crack on the left" + "door is new") joins as a head; a word
in a head-final language that ends like a case ending but is no closed-class word (a verb in -য়) counts as one; a
noun phrase that is the same in shape as an answer ("La puerta no" + "tiene grietas") is read as an answer.

## Headings misheard

A spoken heading decides where everything after it goes, so a misheard one ("Sommery." for "Summary") would send
every later phrase to the wrong field. When a whole phrase, said alone, is close to a field's spoken name in its
language (`FieldDraft::names`) but not equal to it, the core asks: a question of kind `QuestionKind::NearHeading`,
option 0 the phrase as heard, option 1 the name. While it is open, every item holding words said after it names the
question in `disputes` and is shown to confirm; the rule placer shows the phrase itself as not placed. Choosing 1
makes the name the phrase's words (a heading, then), and the next placement places everything again; choosing 0 or
dismissing keeps the words as text. It is never a silent guess.

Closeness is counted in letter edits (insert, delete, replace) per thousand letters of the longer of the phrase and
the name, both in normal form, marks that combine with a letter counted as letters; the limit is the language's
`near_heading_permille`, 300 by default. The default is measured: misheard headings such as "sommery" for "summary"
(285) and "note" for "notes" (200) lie at or below it, ordinary short answers such as "none" (400), "sorry" (571) and
"no" (600) above it; the table is in `crates/shruti-core/src/recognition/heading.rs`. Never asked about: a phrase
with a decisive word the name does not hold ("Not cracked.", "No.", "Left."), a phrase of more words than the name
and one more (a name inside a sentence), and the exact name. When a second hearing wrote the name exactly, that
settles it: the second hearing's words are the phrase, with no question.

## Words per field

A field may carry words recognisers should expect while the cursor stands in it, `FieldDraft.words`: "millimetres"
for a measurement, "left" and "right" for a side. Each hearing's word list is the language's words plus the focused
field's, within `word_list_max`. Only words written in the scripts of the part's language go with a hearing, so a
field's words never cross into another language.

## Two languages in one dictation

With `switch_language_by_script`, an answer refused because its letters belong to another script, when they fit
another language of the settings, has the part heard again in that language, with that language's recognisers and
word list, once per part. The phrase records the language it was finally heard in. It is off by default.

## A third hearing

With `third_hearing`, when two hearings differ in a decisive word and a third recogniser serves the language, the
core asks it too, while the part's sound is still held and within the part's budget. The question then carries
`recommended`: the option two of the three hearings agree on. Nothing is settled for the person: the question stays
open and the phrase stays disputed until they answer. Without a third recogniser, or when its answer is late, the
question is asked as before.

## Ready to sign

`Dictation::readiness()` lists what still stands between a dictation and a signature: open questions, items to
confirm, words not placed (held by nobody, or shown as not placed), parts not heard, runs of parts that never
arrived, parts still being heard or awaited, and whether the dictation broke a rule of its own. `ready` is true
when every list is empty; instruction items (spoken headings) are listed for the person to see but keep nothing
from being ready. It is pure: asking makes no event. The server sends it to every session as a `readiness` message
whenever it changes, so a client (the server's console included) shows the core's answer and never works out its own.

## The history

`shruti_core::history(dictation.events())` reads the event record as a history a person can follow: what was heard
and by whom, where each word went and how sure, what the person changed and when, which questions were asked
(with the recommended option) and how they were answered, which commands were said and what they corrected. Each
entry has its event number and moment. The entries hold the text, since it is the host's record; their `Debug`
form shows text lengths only, so a log never carries words.

## How it works inside

```
 sound ─► door ─► ordered parts ─► recognisers ─► commit ─► placer ─► events
          offsets  numbered by       budget, order,   atomic    spans     numbered,
          checked  the client        fallback,                checked   replayable
                                     second hearing
            └► live words (only what two readings agree on stands still)
```

- **The door.** Every frame names its part, the part's first sample and its own offset. Frames may come in any
  order; they fill their holes. Sound that never arrived is reported at its exact samples. A client that keeps its
  sound is told the offset to send again from. Room for sound is bounded when a dictation starts, made as sound comes
  (by doubling, never past `kept_sound_ms_max`) and holds a part until it is heard; a frame allocates nothing unless
  that room grows, except the copy of sound a reading of live words takes. The copy each
  recogniser receives is never more than the sound held, so a dictation holds at most twice its sound limit.
- **Hearing.** Recognisers are asked in the order of the settings, each with a time budget of its own: a part is given
  up only after each one was asked, so a slow recogniser never uses up the next one's time. The part budget only
  bounds the wait for a better or second answer. An answer is checked before it counts: too long, too many words for its sound, control characters, or letters
  of a script the language does not allow, and the next recogniser is asked. A fallback's text is provisional.
- **Second hearing.** When set, each part is heard by two recognisers. Where they differ in a decisive word (sides,
  negations, numbers: a setting per language) the phrase is marked disputed and the person is asked. Words a language
  lists as equivalent ("18" and "eighteen") raise nothing. An item that holds, stands beside or jumps over disputed
  words names the question and stays "to confirm" until it is answered; the answer keeps its place in the phrase.
- **Order.** Phrases are committed in the order spoken, whatever order the answers come in. A part that never arrives
  is reported with the samples around it.
- **Placement.** A placer proposes items made of spans of heard words. It cannot give text: the core builds it. A
  proposal that doubles or overlaps a word, points outside what was heard, touches the person's text, or separates a
  decisive word from the word after it ("no" from "crack", "12" from "mm") is refused as a whole; words it leaves out are "not placed", and counted.
- **The person's text.** An item the person edited is theirs. Undo takes a phrase out and leaves the person's items
  alone. A placement prepared before the person's last change is refused as stale.
- **Crash.** The events alone rebuild the state that matters. They hold no sound. After a rebuild the client sends
  again the sound of every part not committed; wish ids carry the rebuild's number, so an answer to an old wish is
  never taken for a new one.

## Measured speed and memory

Measured with `cargo test --release -p shruti-core --test measure -- --ignored --nocapture`, on a server with an AMD
EPYC (the container limited to 4 CPUs and 3 GB, the machine shared with another build at the time), Rust 1.100.1,
Linux. One run; the numbers vary with load, the maxima most.

| What | Result |
|---|---|
| One sound frame (1600 samples, 100 ms) | p50 0.30 µs, p99 0.80 µs |
| One cut (a part of 2 s; the hearing wish is made) | p50 4.8 µs, p99 85 µs |
| One tick | p50 0.25 µs, p99 1.3 µs |
| Checking a placement | 0.5 to 0.75 ms per 1000 words; 139 ms for the largest dictation (200,000 words) |
| Memory of one dictation | Measured on 0.1.0 in the npm package (Node 24): 3.0 MB of WebAssembly memory after start, 3.8 MB at most over three dictations of 2 minutes each, reused after `free()`. Since 1.0 the room for sound is made as sound comes (never past `kept_sound_ms_max`) instead of at start, so a dictation holding little sound costs less; not re-measured yet. |
| The simulator | about 1,300 whole dictations, 134,000 checked steps a second, on one CPU |

