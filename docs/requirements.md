# Requirements of shruti-core

Numbered and testable. Every requirement is covered by at least one test that carries its id in a
`// covers:` comment; `cargo xtask check` fails when one has none, and `cargo xtask trace` prints the
table from requirement to test. Guarantee numbers are those of DESIGN.md.

## 1 Nothing throws
| Id | Requirement |
|---|---|
| REQ-THROW-001 | No sequence of commands, answers and moments makes a step panic or end in an internal fault. |
| REQ-THROW-002 | Settings and layouts with any content are checked without panicking; every problem is reported at once. |
| REQ-THROW-003 | A hostile answer (huge, control characters, wrong kind, wrong wish) is a typed refusal or is ignored. |
| REQ-THROW-004 | A finished dictation answers every command with a typed answer, never a fault: a tick is taken and changes nothing, so a host's timer never looks like an error; every other command is refused as finished. |

## 2 Always keeps working
| Id | Requirement |
|---|---|
| REQ-WORK-001 | Every recogniser in the order has a time budget of its own. One that never answers is given up at its budget and the next one is asked; a part is given up only after each recogniser in the order was asked and failed, timed out or was refused. The part budget bounds only the wait for a better or second answer once one answer is in hand. |
| REQ-WORK-002 | After any fault of a recogniser, placer or reader of live words, the next part is heard normally. |
| REQ-WORK-003 | A moment earlier than the last counts as the last; a jump forward ends every wait that is due. |
| REQ-WORK-004 | A stopped dictation finishes within its budgets, whatever the world does or fails to do. |

## 3 Action faults don't halt
| Id | Requirement |
|---|---|
| REQ-HALT-001 | A failing recogniser, placer or reader of live words becomes an entry in the step's failures; the step completes. |
| REQ-HALT-002 | Phrases are written even when every placement fails or is refused. |
| REQ-HALT-003 | When the last placement failed, timed out or was refused, a stopping dictation asks for one more before it finishes, once. |
| REQ-HALT-004 | A placement refused as a whole is asked for once more, and the wish says why; after a second refusal the core itself puts every word no item holds "not placed", in a placement event followed by an event with the reason, so the words stand in the board and the journal. |

## 4 Atomic
| Id | Requirement |
|---|---|
| REQ-ATOM-001 | A placement wrong in any one item changes nothing. |
| REQ-ATOM-002 | A phrase and the questions it raises are committed in one step. |
| REQ-ATOM-003 | When a rule of the core breaks, nothing of that step is committed; the dictation returns to its last good state and answers every later command with the fault. A journal that breaks a rule, word accounting included, is refused by the rebuild. |

## 5 Idempotent
| Id | Requirement |
|---|---|
| REQ-IDEM-001 | A frame, cut, discard, pause, stop, answer or edit sent twice counts once. |
| REQ-IDEM-002 | A committed part is never heard again, also after a rebuild. |
| REQ-IDEM-003 | A late, doubled or unknown answer to a wish changes nothing. |
| REQ-IDEM-004 | Wish ids carry the rebuild's number, so an answer to a wish made before a crash is never taken. |
| REQ-IDEM-005 | A finished dictation rebuilds finished, with no new event; after any other rebuild, words not placed are placed again. |

## 6 One step at a time
| Id | Requirement |
|---|---|
| REQ-ORDER-001 | Parts end (phrase, not heard, discarded, missing) exactly once each, in the order spoken, whatever order results come in. |
| REQ-ORDER-002 | Frames that arrive in another order fill their holes; nothing is lost by reordering. |
| REQ-ORDER-003 | Sound that never arrived is reported at its exact samples. |
| REQ-ORDER-004 | A part that never arrives is reported with the samples around it, once later parts are known and its wait is over. |
| REQ-ORDER-005 | A client that keeps its sound is told the exact offset to send again from, and the refused frame changes nothing. |

## 7 Every word is accounted for
| Id | Requirement |
|---|---|
| REQ-ACC-001 | After every step each heard word is in exactly one place: a field, not placed, an open question, the person's, withdrawn or replaced. |
| REQ-ACC-002 | A placement that drops words is taken, the dropped words are not placed and their number is reported; one that doubles or overlaps words is refused. |
| REQ-ACC-003 | An undo takes its phrase's words out, and the words chosen in answer to its questions; words of other phrases in the removed items go back to "not placed". |

## 8 No word of its own
| Id | Requirement |
|---|---|
| REQ-WORD-001 | The text of every item is built by the core from its spans; a placer cannot give text. |
| REQ-WORD-002 | A span outside its source, of a source that is gone, or of withdrawn or replaced words is refused. |
| REQ-WORD-003 | Changes of form come only from named rules of the engine (numbers, units, by the language's settings): a placer names a rule for a span inside an item, the core computes what it writes, keeps the link to the words heard, and refuses the whole placement when the rule does not apply or the form lies outside its item or over another. |

## Placement on request
| Id | Requirement |
|---|---|
| REQ-AGAIN-001 | `Command::PlaceAgain` asks for a placement although nothing new was heard: a `place` wish in the same step, or, with one under way, exactly one more once it is answered (however often it was asked meanwhile). It is the event `PlaceAsked` and a history line. With placement off it is ignored with `Ignored::PlacementOff` and changes nothing; a finished dictation refuses it. |
| REQ-LAYOUT-001 | `Command::AddField` adds a field, or a group with its fields, at the end of the layout for the rest of the dictation. It is checked as the settings check a layout, with the fields already there; a field the check refuses is refused with `Refused::BadField`, changes nothing, and `Dictation::check_field` lists every problem. Items keep their places; the event `FieldAdded` holds the field, a journal with it reads back, and a rebuild has the same settings; a placement is asked for. Fields are only added. |

## Sentence ends
| Id | Requirement |
|---|---|
| REQ-SENTENCE-001 | A word ending in `.`, `?`, `!`, `;`, `:`, the danda `।` or the double danda `॥` ends a sentence: a decisive word there need not stay with the word after it (`ডান জানালা না।` \| `বাম জানালা ভাঙা।` is no `SplitsDecisive`), and the rule placer cuts its sentences there. |

## 9 The user's text is the user's
| Id | Requirement |
|---|---|
| REQ-USER-001 | An item the person edited is never changed, moved or removed by the engine. |
| REQ-USER-002 | A placement prepared before the person's last edit, undo or answer is refused as stale, and a new one is asked for. |
| REQ-USER-003 | An undo leaves the person's items built from that phrase alone and names them in its event. |
| REQ-USER-004 | Text the person typed in answer to a question is theirs and is never placed by the engine. |
| REQ-USER-005 | Text the person types on at the end of an item is reported with `Edited` for that item: the engine never places a word in it again, and every later item stands after it in spoken order (`Board::items_in_spoken_order`, `spokenOrder` in JSON), behind the typed words, never inside or before them. Words chosen in a late answer stand where they were said, so the order is kept after the answer. |

## 10 Doubt is shown
| Id | Requirement |
|---|---|
| REQ-DOUBT-001 | Text written by a fallback recogniser is marked provisional. |
| REQ-DOUBT-002 | Two hearings that differ in a decisive word mark the phrase as disputed and raise a question while the limit of questions allows; other differences do neither, nor do words a language lists as equivalent (such as "18" and "eighteen"). |
| REQ-DOUBT-003 | An answer in a script the language does not allow is refused, and the next recogniser is asked. |
| REQ-DOUBT-004 | Confidence below the setting marks a phrase as low; a second hearing that was set and did not come marks it unchecked. |
| REQ-DOUBT-005 | Items holding words in doubt are shown as "to confirm", whatever the placer said. |
| REQ-DOUBT-007 | An item that holds, stands directly beside or jumps over words of an open question names that question and is shown "to confirm" until it is answered; no item's text lacks a disputed word without saying so. A dispute answered by the person no longer keeps the phrase's words in doubt; one that could not be asked does. |
| REQ-DOUBT-008 | Words chosen in answer to a question keep the place of the words they replace, also for words only the second hearing had; the core reads the dictation in spoken order with them in it. |
| REQ-DOUBT-009 | A decisive word (a side, a negation, a number) stays in one item with the word after it, unless a sentence ends between them; a placement that separates them, or leaves the second out, is refused as a whole. |
| REQ-DOUBT-010 | An answer that is nothing but a phrase the language lists as invented over silence, or that repeats one run of words more than `repeats_max` times in a row, is refused, and the next recogniser is asked. |
| REQ-DOUBT-015 | Two hearings that say one quantity in other words raise no question: a spoken number against its digits ("twenty five", "25"), a decimal spoken against its digits, a number glued to its unit against the two apart, a unit word against how the language writes it. A quantity that differs, number words that make no number ("five five"), and a word heard as a number ("to", "2") still do. |
| REQ-DOUBT-013 | Decimal digits of every script (Unicode Nd) count as the same digits when two hearings are compared: "১২" and "12" raise no question, "১২" and "13" do. A language's `digit_zero` writes every digit of its phrases, of the second hearing's option and of the number rule in the script of that zero; left out, digits stay as heard. |
| REQ-DOUBT-014 | Two hearings that differ in spelling only raise no question: a letter Unicode writes in two ways, a joiner, a number word and its value in digits, words of one group of `equivalents`. A word whose compared form is that of a decisive word, or holds a digit, is decisive itself, so a difference in it (presence or absence, a side, a number) still raises one. |
| REQ-DOUBT-006 | Decisive words and word lists belong to a language; a hearing wish carries its own language's list only. |
| REQ-DOUBT-011 | A hearing's word list is its language's list and the words of the field the cursor stands in that are written in the language's scripts, each once, within `word_list_max`; when the limit is reached the field's words are kept and the language's fill the rest. |
| REQ-DOUBT-012 | With `third_hearing` set, two hearings that differ in a decisive word are put to the next recogniser of the language before the phrase is written, while the part's sound is held and within the part's budget; its question then names the option two of the three hearings agree on (`recommended`), and nothing is settled without the person. Without a third recogniser, a third answer, or time left, the question is raised as before, with no recommendation. |
| REQ-DOUBT-016 | Every kind of question has the same fields in the same places (Rust `Question`, JSON `{ id, kind, part, words, text, options, recommended }`): `text` is the words to show (option 0) and `options` the choices, so a page that does not know a kind still shows the question by its text and options. Unknown kinds may be ignored for events and wishes, never for questions. |

## 11 Bounded
| Id | Requirement |
|---|---|
| REQ-BOUND-001 | Sound held by one dictation never passes its limit, whatever the rate and block length; a frame over it is refused and changes nothing. |
| REQ-BOUND-002 | Open parts, parts, part length, gaps, events, items, spans and questions each have a limit, and reaching one is a typed answer. New parts and the person's commands stop at the events limit less a reserve that lets work already begun finish, so the events of a dictation never pass their limit; each rebuild adds at most two. |
| REQ-BOUND-003 | Every wish has a moment after which it is no longer awaited. |
| REQ-BOUND-004 | A sound frame allocates no memory in the core, except when the room for sound grows: by doubling, never past `kept_sound_ms_max`, so a few times in a whole dictation. A frame that fits in the room already made allocates nothing. |

## 12 Leaves nothing behind
| Id | Requirement |
|---|---|
| REQ-PRIV-001 | `Debug` of heard text, sound clips and frames shows lengths, never content. |
| REQ-PRIV-002 | Heard words and sound never appear in the `Debug` form of steps, answers, refusals, failures, faults, settings problems, or of the dictation, its board and its durable state. |
| REQ-PRIV-003 | A part's sound is released once it is heard; a finished dictation holds no sound. |

## 13 Same in, same out
| Id | Requirement |
|---|---|
| REQ-SAME-001 | The same seed, commands, moments and answers give the same events, byte for byte. |
| REQ-SAME-002 | The encoding is canonical and starts with its version. |
| REQ-SAME-003 | Rebuilding from the events gives the same durable state as the live run, at every step. |
| REQ-SAME-004 | Fixed seeds give fixed digests, the same on Linux and Windows. |
| REQ-SAME-005 | The journal's bytes decode back to the same events, strictly: a truncated, damaged or non-canonical journal is a typed error, never a panic or a different journal. |

## One sentence or two
Where typed words meet said words, and where a part ends without its stop, the words are one
sentence only where the first cannot end or the second cannot begin (`Language::joint`,
`Language::after_typed`; the guide's "One sentence or two").

| Id | Requirement |
|---|---|
| REQ-JOIN-001 | Words said after words the person typed never join a typed sentence silently: `Language::after_typed` says one sentence only where the typed words cannot end there (a determiner, an adposition, a conjunction, in a head-initial language an auxiliary or a negator, or in a head-final one a word with a case ending); otherwise it gives the language's stop (a stop of the rule, not a heard word) to write between, or, when the language has no stop or the evidence disagrees, says to keep the said words in an item of their own. |
| REQ-JOIN-002 | Two parts are one sentence only where the first cannot end, or the second cannot begin: an adposition or coordinator first without a clause of its own, an auxiliary first, a number and its units alone, or a word to be the head of a side said before its noun. A capital or small first letter counts only where the text shows case. |
| REQ-JOIN-003 | A yes or no after a label (`:`, `-`, `?`) or after a word that does not govern it closes its sentence; a command, or a yes or no and a comma, never joins; a stop written after a word that cannot end is not believed. |
| REQ-JOIN-004 | A pause in the word times only adds evidence: where a join rests on weak evidence (a head, a one-word phrase, case) and the speaker paused at least `JOIN_PAUSE_MS`, the two are kept apart and marked unsure; without word times the words decide alone, and none of the ordinary cases of the tests is left unsure. |
| REQ-JOIN-005 | The rule names no word of any language: it reads the language's grammar, and a test checks its source for words. |
| REQ-JOIN-007 | The rule placer cuts sentences by this rule: a part that goes on the sentence before is routed with it, a stop written after a word that cannot end does not cut, and two sentences cut where a part ended without its stop are two items, never one, also in one field; a new sentence the rule was unsure of is shown "to confirm". |
| REQ-JOIN-008 | A noun phrase left open at a part's end is undecidable from the words: in a head-initial language an adposition, a determiner and one word ("on the north") before a next part whose first word can be its head; in a head-final one a genitive and one word without a case ending before a word that is, or by an ending the language lists as ambiguous (case or verb) may be, case-marked. Without word times the two are kept apart and marked unsure, with the reason (`JoinReason::OpenObject`, `OpenGenitive`); with word times, no pause joins them and a pause keeps them two. A next part that starts a new noun phrase (a determiner, or a modifier and a noun) is two. |
| REQ-JOIN-009 | The joining rule after typed words is offered to hosts through the JSON engine and both npm packages (`afterTyped(typed, said, code?)`), as `{ join, reason, between }`; a language the settings do not have is refused with an error naming it. |
| REQ-JOIN-006 | The grammar is a language setting (`LanguageDraft::grammar`): closed word classes by their Universal Dependencies tags, words that need a head, case endings, head direction and stop. Data is shipped for `en`, `bn` and `es`; a grammar the host gives is kept through the byte form; a language with no grammar never joins on its words. |

## Fixed when it compiles
| Id | Requirement |
|---|---|
| REQ-TYPE-001 | A dictation can only be started from checked settings; checked settings can only be made by the check. |
| REQ-TYPE-002 | Sample offsets, sample counts, moments, durations, part numbers, event numbers and revisions are types of their own and do not mix. |
| REQ-TYPE-003 | A proposed placement has no field for text. |

## Silence, short words and provisional answers
| Id | Requirement |
|---|---|
| REQ-QUIET-001 | A recogniser's answer whose text is empty or only spaces ends the part as heard nothing: no other recogniser is asked, neither the next in the order nor a second hearing, and the asks still awaited are forgotten. When the host's cut said no voice was heard (`voiced: false`), the part ends as silence: no phrase, but a not-heard ending with the reason `Unvoiced` and the part's first sample and length, which is not in `readiness().not_heard`, keeps nothing from being ready and is named in `history()`. |
| REQ-QUIET-002 | When the cut said a voice was heard (`voiced: true`, the default when unknown), an empty answer ends the part as not heard with the reason `EmptyAnswer`, with its first sample and length; it is listed in `readiness().not_heard` (not ready) and in `history()`. |
| REQ-QUIET-003 | A recogniser with `shortest_ms` above 0 is not sent a part shorter than that; the next recogniser in the order that takes the part is asked instead. `shortest_ms` is bounded (0 to 10 000 ms). |
| REQ-QUIET-004 | A part shorter than every recogniser of its language takes ends without a hearing: as silence (not heard, reason `Unvoiced`, with its first sample and length, not in `readiness().not_heard`) when the cut said no voice was heard, else not heard with the reason `TooShort`, with its first sample and length, listed in `readiness().not_heard` and `history()`, so that a short word such as a "no" never vanishes unseen. |
| REQ-QUIET-005 | A recogniser may mark its answer provisional (`provisional` on `Heard` and `HeardTimed`); the phrase is then provisional as a fallback's is, and every item holding its words is shown "to confirm". |
| REQ-QUIET-006 | In JSON, `voiced` of a cut defaults to true and `provisional` of an answer to false; both are written back and read back unchanged. |
| REQ-QUIET-007 | A part whose cut said no voice was heard is still asked about, but its hearing wish carries no word list (`HearWish::words` empty, `HearWish::voiced` false); a part with a voice gets the language's list. |
| REQ-QUIET-008 | Words a recogniser writes for a part whose cut said no voice was heard make a phrase marked `from_unvoiced` (`fromUnvoiced: true` in JSON, only when set). In the journal the marked phrase has an event tag of its own (23, the phrase's body unchanged) and `Unvoiced` a reason tag of its own (7): both read back unchanged, journals written before read as they were, and an older reader refuses the new tags. |

## Traced to the sound
| Id | Requirement |
|---|---|
| REQ-TRACE-001 | When a recogniser gives word times, the core checks them (one per word, never running backwards, inside the part) and keeps them; any placed words can be traced to the stretch of sound they were said in. Times that do not fit refuse the answer, and the next recogniser is asked. |

## Hearing in another language
| Id | Requirement |
|---|---|
| REQ-LANG-001 | With `switch_language_by_script` set, an answer refused for its script whose letters fit another language of the settings has the part heard again in that language, with its recognisers and word list, once per part and only while no answer is in hand; the phrase records the language it was heard in. Off by default. |

## Ready to sign
| Id | Requirement |
|---|---|
| REQ-SIGN-001 | `Dictation::readiness` lists open questions, items to confirm, words not placed (left out by every item, and shown as not placed), instruction items, parts not heard, runs of missing parts, parts being heard and parts still awaited; it is ready only when all of these but the instructions are empty and the dictation is not broken. |
| REQ-SIGN-002 | The check is pure: it changes nothing, makes no event, and gives the same answer for the same state. |

## Audit trail
| Id | Requirement |
|---|---|
| REQ-AUDIT-001 | `history(events)` reads the event record as a history in event order: what was heard (with its language and doubt), where words went, what the person changed, which questions were asked and how they were answered, spoken commands and corrections with both texts, each with its event number and moment; every event is named. |
| REQ-AUDIT-002 | The history is pure (the same events give the same history; a rebuild only adds) and its `Debug` form holds no heard or typed word. |

## Spoken commands
| Id | Requirement |
|---|---|
| REQ-VOICE-001 | A phrase that is, as a whole, one of the language's command phrases is a command: "scratch that" takes out the phrase before it and itself, as an event, leaving the person's items theirs. The same words inside a longer phrase are just words. |
| REQ-VOICE-002 | "no, <word>" (a pattern of the language's settings), with one heard decisive word, replaces the decisive word of the phrase before by that heard word when the phrase has exactly one (otherwise REQ-FIX-004), as an amendment that keeps its place; the old word is marked replaced and the engine's items holding it are taken away, in events. A word the person holds or a question waits on is never corrected. |
| REQ-VOICE-003 | "change <a> to <b>" replaces the one occurrence (REQ-FIX-004) of the heard words `a` (compared in their compared form, in one source, free of the person and of questions) in the last `correction_reach_phrases` phrases by the heard words `b`, as an amendment that keeps its place. |
| REQ-VOICE-004 | "next row" moves the cursor to the next row of the group its field is in; "go to <name>" moves it to the field the language calls so (spoken names per language and field, from the settings). Each move is an event. |
| REQ-VOICE-005 | Command phrases and patterns are settings, checked as a whole (a fixed phrase takes no heard words; a pattern has a prefix, and a middle exactly when it is a change; spoken names of fields name a language of the settings and a field that takes words, once per language). A phrase is a command only when all of it fits; a command's own words are withdrawn in the same step. A command that cannot act, or a correction whose words two hearings heard differently, stays as words. |
| REQ-VOICE-006 | A fixed command the language switches on in `trailing_commands` also acts at the end of a longer phrase, but only where it is a sentence of its own or stands after a pause of `command_pause_ms` in the word times; anywhere else, and when a dispute meets its words, it stays as words. Its own words are withdrawn; "scratch that" there undoes its phrase (or, with `undo_last_sentence`, only the sentence before it). Nothing is switched on by default, and a command that moves the cursor cannot be switched on. The words taken are worked out again from the events. |
| REQ-VOICE-008 | With a language's `undo_last_sentence` on, "scratch that" (said alone, or at the end of a phrase) takes back only the last sentence of the phrase, back to a sentence end or a pause in the word times: its words are withdrawn and the engine's items holding them go. A phrase of one sentence, or a last sentence with a word the person holds or a question waits on, is undone as a whole. Off (the default), the whole phrase goes, as in 0.1.0. |
| REQ-VOICE-007 | Corrections never eat findings: "no" followed by anything but one heard decisive word ("No crack.", "No left window.", "No."), in any language ("না ফাটল।"), stays as words, and so does a correction with no decisive word before it. |
| REQ-VOICE-009 | Text commands (`NewLine`, `NewParagraph`, `FullStop`), each a phrase said alone, are no action: their words stay, and the item holding all of them gets the form of the rule of the same name from the core, so its text shows a line break, an empty line or a full stop joined to the word before, with the heard words as the source. Several phrases may name one command; inside a longer phrase they are words. The rule placer sends such a phrase where the sentence before it went. |
| REQ-VOICE-010 | `StopDictation` is a `Spoken` event the host acts on, its words withdrawn; `NextField` and `PreviousField` move the cursor to the next or previous field of the layout that takes words (with no cursor, "next field" goes to the first), as an event; a move that cannot be made stays words. |
| REQ-VOICE-011 | A phrase is compared with its words in normal form, where marks that combine with a letter (vowel signs, hasanta, nukta) count as letters and a closing full stop or danda (`।`, `॥`) is punctuation: `মুছে দাও` matches with and without `।`. |

## Headings misheard
| Id | Requirement |
|---|---|
| REQ-HEAD-001 | A phrase that, as a whole and said alone, is close to a spoken name of a field in its language (`FieldDraft::names`) but not equal to it raises a question of kind `NearHeading`, holding all its words, with the phrase as heard as option 0 and the name as option 1; never a silent guess. While it is open, every engine item holding a word of a later phrase (or of an answer standing in one) names it and is shown to confirm; choosing the name makes it the phrase's words, and everything is placed again. |
| REQ-HEAD-002 | Closeness is letter edits per thousand letters of the longer of the phrase and the name, in normal form; the limit is a setting per language, `near_heading_permille` (0 to 500, 0 never asks), with a measured default (300) that separates misheard headings from ordinary short answers, held by a table in a test. |
| REQ-HEAD-003 | Stays text, with no question: a phrase holding a decisive word the name does not hold ("Not cracked.", "No.", "Left."), a phrase of more words than the name and one more (a name inside a longer sentence), and the exact name. |
| REQ-HEAD-004 | The limit is read from settings with a default when left out, so earlier settings load unchanged; it is written in a journal only when not 0, behind a flag bit, so the encoding version stays 5 and a 0.1.0 journal reads (with the limit at 0, as it ran) and encodes to the same bytes. |
| REQ-HEAD-005 | When the first hearing is close to a name and the second hearing wrote that name exactly, the second hearing's answer is the phrase, with no question. |
| REQ-HEAD-006 | The rule placer shows a phrase waiting in a `NearHeading` question as not placed, to confirm, and routes the sentences after it to confirm until the next heading. |

## Spoken changes not carried out

| Id | Requirement |
|---|---|
| REQ-FIX-001 | A spoken change ("scratch that", "no, <word>", "change <a> to <b>") that cannot be carried out for certain is not carried out: a `NotCarriedOut` event gives its part, its command and one reason of a closed list (`NotCarriedOut`: target unknown with the part not heard, no target, several targets, already that value, a decisive word hidden in a longer word, belongs to the person, a question waits on it); its words stay as words, to be placed, and the board lists it (`Board::unmade`, JSON `changesNotMade`) until its phrase is undone. Never a silent guess, never vanished words. |
| REQ-FIX-002 | A spoken change never reaches past a part that ended not heard or missing, after the phrase before the command: "scratch that", "no, <word>" and "change <a> to <b>" come back as target unknown, naming the nearest such part (`missing_part`), and wait. 0.1.0 changed the phrase before the part not heard. |
| REQ-FIX-004 | A change that cannot be carried out for certain says why: no target (no phrase before, no decisive word in it, no such words in reach), several targets (more than one decisive word in the phrase before: "Left window and right door." / "No, right."; the words `a` more than once in the newest phrase holding them), already that value ("Right window." / "No, right."; "change right to right"), a decisive word hidden in a longer word the language lists ("left-to-right", "rightward", "ডানদিকটা", "বামপাশে"). Never a silent guess, never vanished words; a certain change ("Crack in the left window." / "No, right.") is still carried out. |
| REQ-FIX-005 | A language's `hidden_decisive` (JSON `hiddenDecisive`, default none) lists longer words that hold a decisive word; its `agreements` (JSON `agreements`, default: for English "that's right", "that is right", "correct", for other languages none) lists phrases of agreement: "no, <agreement>" ("No, that's right.") is never a change and stays words. Both are written in the byte form behind their own bit of the `digits_are_decisive` byte, only when set, so earlier journals and digests stay the same. |
| REQ-FIX-006 | Every carried-out spoken change of a decisive word (the replaced or the new words hold one) leaves a mark to confirm with both readings: its amendment keeps the words it replaced (`SourceText::was`), `Board::changed_readings` (JSON board `changedReadings`, `{ source, now, was }`) lists it while a word of it is live, so a page shows "right (was left)", and the engine's items holding its words are shown to confirm and listed in `readiness().to_confirm`. A change of words that are not decisive needs no mark. |
| REQ-FIX-007 | A spoken change that means words of an item the person edited, or text they typed, is refused alone as `BelongsToPerson { item }` (`None` for typed text), and one that means words a question waits on as `WaitsOnQuestion { question }`; its words stay, and everything else of the dictation is taken as before. A change never skips such words for older free ones. A placement stays taken or refused as a whole (guarantee 4): one that claims a word of the person's is refused as before (`PersonsWords`), since a placement that drops some of its items would no longer be the placement the placer proposed. |
| REQ-FIX-003 | `Command::LateText { part, text }` gives the text of a part that ended not heard or missing; it is taken once per part and only for such a part, with words, within `answer_chars_max`. Its words become the part's phrase in spoken order (`LateText` event), the part is no longer listed as not heard, and every change waiting on the part is carried out on that part alone, in the same step and by events, so replaying them gives the same result; a change still uncertain on it says why and waits no more. |

## Live words
| Id | Requirement |
|---|---|
| REQ-LIVE-001 | A word of live text stands still once two readings in a row agree on it, except the last word of a reading and a number at the end, which may still grow; repeated words are kept. |
| REQ-LIVE-002 | Live words are read for open parts only, one reading at a time, after the set amount of new sound. |

## Simulation
| Id | Requirement |
|---|---|
| REQ-SIM-001 | Seeded whole dictations with every fault of the world keep all checks at every step; a failing seed is printed and runs again alone. |

## Cost as a dictation grows
| Id | Requirement |
|---|---|
| REQ-PERF-001 | Reading the board in spoken order costs time in line with the words, not words times phrases. The board's JSON is written straight out and is byte for byte what 0.1.0 wrote for the same commands. |
| REQ-PERF-002 | `board_changes(since)` gives only the items and phrase readings that changed after event `since`. Applied in order to an empty board, the changes give the board after every step, through undos, late and refused answers, edits and rebuilds. An event not reached yet answers `ReadWhole`, never a partial list. |
| REQ-PERF-003 | Finding the events after an event costs time in line with the events returned, not with all the events. |
| REQ-PERF-004 | The room for sound is made as sound needs it, up to `kept_sound_ms_max` and never past it. Blocks given back are reused first. |

# Requirements of shruti-place

| Id | Requirement |
|---|---|
| REQ-PLACE-001 | The rule placer marks a sentence that is nothing but a field's heading as an instruction (counted, never written in a field) and sends the words after it to that field; otherwise a sentence goes to the field whose terms it holds most (a tie to the first on the page), else to the cursor's field to confirm, else "not placed". |
| REQ-PLACE-002 | A model's value becomes spans of heard words, found whole and in spoken order; a value not heard is dropped and counted, never written; words no value took are shown as not placed. |
| REQ-PLACE-003 | A description of fields is checked against the layout: unknown fields, groups, doubled fields and over-long headings are reported at once. |
| REQ-PLACE-004 | The core takes every proposal of the rule placer: no refusal and no word left out. |
| REQ-PLACE-005 | Anchoring is strict: a heard word matches a value's word only when equal apart from case and closing punctuation at its end (`. , ; : ! ? । ॥`), so a sign, unit or currency is part of the value ("-5" never matches "5", nor "5%"); a value that more than one free run of heard words could be is placed at the first and shown to confirm, never picked silently. |
| REQ-PLACE-006 | The rule placer answers JavaScript too (`dictation.placeByRules(wish, description)` in `@fhr-den/symlab-shruti`, `Engine::place_by_rules` in `shruti-wasm`): for the same dictation and the same fields it gives the `placed` answer `RulePlacer` gives, byte for byte as `wish_answer_json` writes it, and the core takes it with no refusal; a wish that is not a `place` wish, or a description that is not one or does not fit the layout, is an error that names every fault. |

# Requirements of shruti-place-ai

Ready-made placers that ask a language model where heard words belong.

| Id | Requirement |
|---|---|
| REQ-AIPLACE-001 | The AI placer asks with the heard words a placer may place (`free_words`, read from `Board::reading()`), numbered in spoken order and marked when an open question holds them, the described fields (other names, terms, rows) and the cursor, and a JSON schema of field -> list of `{from, to, text, row, unsure}` (`from` and `to` the numbers of the first and last heard word taken, both included) with every field required and no other key; the Anthropic adapter sends it as `output_config.format` `json_schema` to `/v1/messages`, the OpenAI-compatible adapter as a strict `json_schema` `response_format` to `/v1/chat/completions`. With no word to place, nothing is asked. |
| REQ-AIPLACE-002 | The model can only choose words: the proposal's spans are built from each value's word numbers, never by looking its text up (`shruti_place::anchor` is not used). A value is dropped and counted, never written, and its words stay not placed, when its numbers are out of range or backwards, take a word an earlier value took or an open question holds, or when its `text` is not the heard words it names, word for word and byte for byte apart from case (a heard `-5` copied as `5`, a heard `No.` copied as `no`, a "correction", a reworded or invented value). An unsure value is proposed to confirm. |
| REQ-AIPLACE-003 | Every proposal the AI placer makes from an answer that keeps the schema is spans of heard words that the core takes with no placement refusal; an unsure value is shown to confirm. |
| REQ-AIPLACE-004 | The Anthropic adapter sends the model (default the latest recommended Claude model), `anthropic-version`, the key in `x-api-key`, no sampling parameter, and reads only an answer with `stop_reason` `end_turn`, its last text block. |
| REQ-AIPLACE-005 | An answer that is not JSON, breaks the schema (a missing, unknown or mistyped key, a row the field cannot have), holds more values than heard words, is cut short, passes the bounded read, or comes after the budget is a typed failure (`Broken`, `TimedOut`), within the budget; a refusal is `Refused`, a provider out of reach `Unavailable`. Each maps onto `WishFailed`, so the core asks again or leaves the words not placed. |
| REQ-AIPLACE-006 | `Fallback` asks its second placer when the first fails, and counts it; the AI placer with `RulePlace` as the second places by rules when the model is out of reach, also through the driver. |
| REQ-AIPLACE-007 | No key or heard word appears in the `Debug` form, the report or the errors of the placers, models and settings; keys are a type whose `Debug` is redacted; the library reads no key from the environment; plain `http://` goes to this computer only (the name `localhost` or a loopback address; never a name that only starts like one, such as `127.host.example`), unless the host allows it. |
| REQ-AIPLACE-008 | A time or size setting is refused when set (`SetupError::BadLimit`) when it is 0 or above its most: the time to connect (most a minute), the bytes of an answer (most 16 MiB), the tokens the model may write (most 1 000 000). |

# Requirements of shruti-server

The hub and its sessions, before any transport. Every transport runs the contract suite
(`shruti_server::contract`), so these hold for gRPC, WebSocket, server-sent events and HTTP alike.

| Id | Requirement |
|---|---|
| REQ-SERVER-001 | Nobody gets in by default: a hub without an authorisation hook refuses every open and attach. |
| REQ-SERVER-002 | The role is checked for every message: a speaker may send every command, an editor only the person's commands (language, focus, undo, answer, edited), a viewer none. A message outside the role is answered "not allowed", changes nothing, and the session goes on. |
| REQ-SERVER-003 | The host's hook is asked for every open, attach and message; a right withdrawn (by the hook at the next message, or by a revoke call) ends the session with the reason "revoked". |
| REQ-SERVER-004 | One speaker at a time per dictation: a second speaker is refused with "speaker present"; when the host allows takeover, the first speaker's session ends with "replaced". |
| REQ-SERVER-005 | The commands of every session go into the one dictation one step at a time, unchanged and in the order they arrive; a command sent twice counts once, as the core says. |
| REQ-SERVER-006 | Every session of a dictation gets every event once, in the order of its numbers, and the live words, notes and failures of each step; only the sender gets the answer to its message. |
| REQ-SERVER-007 | A client that attaches after event `n` gets exactly the events after `n`. When they are more than the hub sends one by one, or `n` is beyond the last event, it gets a snapshot of the board with the number of the last event instead, never a silent gap. An unknown or expired dictation is refused as gone. |
| REQ-SERVER-008 | The events of a step are written to the journal before any client sees them; when the journal fails, nothing of that step is shown, the dictation ends with the reason "journal failed", and its journal is deleted. |
| REQ-SERVER-009 | A new hub on the same journal rebuilds every dictation that has not expired; a client attaches to it again, and its speaker is told the part and offset to send sound again from. |
| REQ-SERVER-010 | A dictation with no session for `resume_seconds` is ended and its journal deleted. On start, expired journals and journals that cannot be read or rebuilt are deleted before anything is rebuilt, and listed. |
| REQ-SERVER-011 | The hub's totals (dictations, sound room reserved by all dictations, sessions per dictation) and settings are held to their limits with typed refusals; the room of a dictation that ended is free again. |
| REQ-SERVER-012 | Each session has a bounded queue; a full one ends that session with "too slow", after what it held, and the dictation and the other sessions go on without waiting. |
| REQ-SERVER-013 | Dictation ids come from an injected source (random by default, counting in tests); an id from outside holds only letters, digits, `-` and `_`, at most 64, and never a path. |
| REQ-SERVER-014 | The journal holds events only, never sound; heard words and the caller's name never appear in the `Debug` form of messages, sessions or callers. |
| REQ-SERVER-015 | The file journal syncs every record to disk before the step is shown, drops a last record cut short by a crash, refuses a damaged one, and deletes the file with its dictation. |
| REQ-SERVER-016 | The hub in process keeps the transport contract suite. |
| REQ-SERVER-017 | The same caller attaching as speaker with events it already has (a resume) replaces its earlier speaker session, which is closed as "replaced"; another caller is still refused as "speaker present". |
| REQ-SERVER-018 | A snapshot carries the person's cursor as it stands, with the board. |
| REQ-SERVER-020 | A caller may act for a person (`on_behalf_of` in its hello) only when the hook allows it to delegate; the hook sees both names; a revoke by either name ends the sessions that carry it, and no other; `Debug` shows only the names' lengths. |
| REQ-SERVER-019 | A host's worlds get the dictation's id when it opens and when it is rebuilt, so a recogniser can send it (an HTTP recogniser's `Idempotency-Key`). |
| REQ-SERVER-021 | The hub sends every session the core's `Dictation::readiness` as a `readiness` message when it begins and whenever it changes; a client (the console included) shows it and never works it out itself. After a dictation with a question open, and after it is answered, the last one a client got equals the core's readiness of the same events. |
| REQ-SERVER-022 | A new hub trims every journal after its last whole record before reading it (`Journal::trim`; the file journal cuts the file and syncs it), so a record torn by a crash never makes a later record unreadable: after a torn write, a restart, more records and another restart, nothing is lost and nothing deleted. |
| REQ-SERVER-023 | A session whose caller acts for a person is asked the delegate right again with every message; once it is withdrawn, the next message ends the session as revoked. |
| REQ-SERVER-024 | Each principal (the caller's own name) has its own limits over the hub: `dictations_per_principal_max` live dictations it opened (default 16) and `sessions_per_principal_max` sessions at once (default 64), refused as over the limit by name; a session that leaves gives its slot back. |
| REQ-SERVER-025 | A dictation that is busy (a recogniser hearing one of its parts) holds up no other: the hub's tick skips it and its next deadline counts it as due 50 ms later; a dictation starts (and syncs its first journal record) without holding the registry. |
| REQ-SERVER-026 | The `Debug` form of a dictation id shows only its first four characters. |
| REQ-SERVER-027 | The file journal's folder is created private to its owner (mode 0700 on Unix). |
| REQ-SERVER-028 | A speaker's welcome gives it a lease; a speaker resuming with that lease replaces its own earlier connection. Under `takeover = "explicit"` nobody else takes the speaker unless the hello asks to (`takeOver`), and a stale connection of the same caller without the lease is refused with "speaker present"; under `"never"` even asking is refused; `"sameCaller"` keeps 1.0's rule. A takeover gives a new lease, and the old one resumes nothing. |
| REQ-SERVER-029 | The per-caller limits (dictations and sessions) count per person a service acts for (`onBehalfOf`), keyed with the service's name, so one service acting for many people does not share one person's limits among them all; a caller acting for itself is counted by its own name. |
| REQ-SERVER-030 | A host opens a dictation for a person with no session (`open_unattended`), reads its committed events after the last it acked, acks them (an ack never goes back), and ends it with its reason (sessions closed as withdrawn, with the reason). With `commit_hold_ms` set, an ended or expired dictation whose events are not all acked is kept until they are, for that long at most; one that goes unacked is reported once, with its first and last unacked event and the phrases and words among them. |
| REQ-SERVER-031 | `Hub::drain(retry_after_ms)`: from then on a new dictation (also one a host opens) or session (open or attach) is refused as `Draining { retry_after_ms }`, and every session ends with `GoAway { retry_after_ms }` as its last message (`CloseReason::Draining`); a dictation busy hearing ends its sessions once the hearing is done and its phrase journalled. The dictations stay, waiting for their clients; `busy()` counts those a call holds, and `with_journal_held` runs code while no record is being written. |
| REQ-SERVER-032 | A speaker's welcome says where it goes on (`nextPart`, `nextPartStart`): the part after every part the hub has seen or committed, and the sample after the sound of every part it holds, hears or committed. A speaker that takes over numbers its parts from there, so two speakers never write the same part. Other roles are told nothing of it. |
| REQ-SERVER-033 | A speaker that says it hands over (`handsOver`) and is taken over by a hello that asks to (`takeOver`) is sent `handingOver { waitMs: 1500 }`; the new speaker's welcome waits until the old speaker has left (after sending the rest of its sound) or the wait ends, and says where to go on after everything the old one sent. Meanwhile any other speaker is refused with "speaker present". A speaker that did not say it hands over is replaced at once, as before. |
| REQ-SERVER-034 | When a speaker that hands over has not left by the end of the wait, the hub holds its open part, up to three parts after it and the sound of the time since its last sound came (at most 10 s) and a second more, for the hub's resume time (`Command::Reserve`), welcomes the new speaker after the held range and closes the old session as replaced. A held part is neither cut at what arrived nor missing while held; later parts wait for it, and readiness shows it awaited. |
| REQ-SERVER-035 | The replaced speaker coming back with its lease while parts are held for it is attached to send them and told `handingOver` after its catch-up; it may send only the sound, cuts and discards of held parts within the held sound, under their own part numbers and samples (anything else is not allowed). When it leaves, the held parts it sent nothing for are discarded and the hold ends; every part then commits in order. |
| REQ-SERVER-036 | Held parts that never come: when the hold ends, the open part is cut at what arrived (with the `cutByEngine` note) and the parts that never came are reported missing, in readiness too. |
| REQ-SERVER-037 | A hold is kept beside the dictation's journal, never in its records (`Journal::keep_hold`; the file journal's `<id>.journal.hold`, written to a temporary file, synced and renamed over the one before): the byte 0, the encoding's version, the hold's own version (1), its kind and its fields (the replaced speaker's lease, the first and last part, the sample after the held sound, the moment it ends and the leases given), read strictly. It is removed when the hold ends or is released and when the journal is deleted; the journal's records during a hold are records of events only, so a hub older than this one reads the journal as before and only loses the hold. |
| REQ-SERVER-038 | A new hub after a crash or a restart holds again every journalled hold that has neither ended nor been released, from the first part not committed, until the moment it was held until on the hub's clock; it numbers later leases after those given, so no later speaker gets the held lease. Within the hold no held part is missing or cut at what arrived, the new speaker is welcomed after the held range, and the replaced speaker coming back with its lease sends what was held for it as `REQ-SERVER-035` says, so every part ends as it would have without the crash: zero loss, nothing missing. |
| REQ-SERVER-039 | Held parts that never come after a crash or a restart end when the hold would have without it, on the hub's clock: not before, and then as `REQ-SERVER-036` says; the sound of a held part that came before the crash went with the hub, as all sound in hand does, so such a part is missing with the parts that never came. |
| REQ-SERVER-040 | A dictation's details are kept beside its journal, never in its records (`Journal::keep_beside(.., Beside::Details, ..)`; the file journal's `<id>.journal.meta`, written to a temporary file, synced, renamed over the one before and the folder synced), before its first record: its owner (the name its limits count against), the profile it was opened from and the host's notes (`open_unattended_noted`, `Hub::note`: at most 1000, a key of 1 to 256 bytes, a value of at most 4096). The bytes: the byte 0, the encoding's version, their own version (1), the kind (2) and the fields, read strictly. A new hub rebuilds the dictation with them: its owner counts for its limits and the host's world again, and `Hub::status` gives the owner, profile and notes as before the restart. A journal with nothing beside it (an older hub wrote it) or with details that do not read is rebuilt as before, never refused; what an older hub left beside a journal it deleted, and a temporary file a crash left, are removed at the next start (`Journal::tidy`). The journal's records are unchanged, so an older hub reads them as before and only loses what is kept beside them. |
| REQ-SERVER-041 | The host's ack is kept beside the journal whenever it moves on (`Beside::Acked`; the file journal's `<id>.journal.acks`, written as the details are; the kind 3 and the last acked seq). After a restart the host's pull goes on after the last ack: every event not acked comes again, in order, and no acked one; an ack that could not be kept, or an ack file that does not read, gives those events again (at least once, never fewer). |
| REQ-SERVER-042 | The host reads a dictation's committed events (`Hub::events_after`) and its owner (`Hub::owner_of`) without waiting for the dictation: a recogniser hearing its next part holds the read up not at all. Whenever a dictation journals new events, before any session sees them, the hub tells every waker the host registered (`Hub::on_news`), also for a dictation opened after the waker was registered. |

# Requirements of shruti-hear

## The HTTP recogniser (feature `http`)
| Id | Requirement |
|---|---|
| REQ-HTTP-001 | The HTTP recogniser sends `POST {address}/v1/audio/transcriptions` with the clip as a 16-bit mono WAV at the clip's rate, the model, the language always named (its code without region), the word list as a prompt of whole words within a character cap, `response_format=verbose_json` and, when asked, `timestamp_granularities[]=word`; a server that refuses `verbose_json` with 400, 415 or 422 and a body naming the response format is asked again for `json` within the same budget, and for `json` from then on. |
| REQ-HTTP-002 | The request's budget is a hard deadline: connecting, sending and reading end by it, and a server too slow is answered `TimedOut` within the budget and the contract's slack. |
| REQ-HTTP-003 | An empty clip is refused before anything is sent. A key refused (401, 403) is `Auth`, a quota used up (402, 429) is `Quota`, any other refusal of the request (4xx) is `Rejected` with its status; a server out of reach (connection refused, 5xx) is `Unavailable`; an answer that is not JSON, has no text or passes the bounded read is `Broken`. |
| REQ-HTTP-004 | Word times the server gives in seconds become `WordTime` in milliseconds; the driver passes them on only when they fit the text (one per word, in order, inside the clip), and otherwise answers the text alone. |
| REQ-HTTP-005 | With a dictation id set by the host, each hearing sends `Idempotency-Key: <dictation id>-<request key>` from the wish's `request_key`; without one, no such header. |
| REQ-HTTP-006 | No key, sound, word or heard text appears in the `Debug` form or the errors of the recogniser and its settings; keys are a type whose `Debug` is redacted; the library reads no key from the environment; plain `http://` goes to this computer only, unless the host allows it (the name `localhost` or a loopback address; never a name that only starts like one). |
| REQ-HTTP-007 | The HTTP recogniser keeps the recogniser contract (`contract::check`) against a fake server. |
| REQ-HTTP-008 | A clip is sent again only for the format fallback of REQ-HTTP-001: any other refusal (a 400, 415 or 422 that does not name the response format, a 413 for a clip too large, any other status) is answered at once and the clip is not uploaded again. |
| REQ-HTTP-009 | A time or size setting is refused when set (`HttpSetupError::BadLimit`): the time to connect 0 or above a minute, the bytes of an answer 0 or above 64 MiB, the bytes of sound 0 or above 1 GiB, the prompt's characters above 8 192 (0 sends no prompt). |

## The configurable JSON recogniser (feature `http`)
| Id | Requirement |
|---|---|
| REQ-HTTPJSON-001 | `HttpJsonRecogniser` sends the clip as a 16-bit mono WAV, raw (`Content-Type: audio/wav`) or as one file of a multipart form under a configured field and a file name that says nothing about the sound; the language as a query parameter, a form field or not at all, under a configured name and mapped per language to the provider's code; the key in a configured header with an optional prefix; fixed fields per recogniser and per language (form fields or query parameters); and the word list as a repeated field, or not at all, switchable per language. |
| REQ-HTTPJSON-002 | The answer is read by dot paths: text, words, a word's text, type (only the configured word type counts; the configured spacing type separates words; other types are skipped; pieces between spacings are joined into one word), confidence (0 to 1) or log-probability, a provisional flag and a silence flag. The phrase's confidence is the lowest word confidence. |
| REQ-HTTPJSON-003 | When the words, after joining, are not the words of the text one by one, the whole word list (times and confidences) is dropped and the text is kept. |
| REQ-HTTPJSON-004 | Empty text, or the silence flag set, is answered as heard with empty text (silence), never as an error. |
| REQ-HTTPJSON-005 | Any status but 200 is answered as the HTTP recogniser answers it (`Auth`, `Quota`, `Rejected`, `Unavailable`, `TimedOut`), so the core asks the next recogniser; the budget, limits, key secrecy and loopback rules of the HTTP recogniser hold. |
| REQ-HTTPJSON-006 | The JSON recogniser keeps the recogniser contract (`contract::check`) against fake servers of both shapes (raw WAV with a bearer key; multipart with a key header). |

# Requirements of shruti-serve

The transports of the hub and the `shruti-server` binary. Every transport is a thin adapter around
`shruti_server::Session` and keeps the same contract suite.

| Id | Requirement |
|---|---|
| REQ-SERVE-001 | Every transport keeps the contract suite of `shruti_server` through real sockets on 127.0.0.1: gRPC over HTTP/2 (h2c and TLS); WebSocket over HTTP/1.1 (plain and TLS) and HTTP/2 (extended CONNECT); server-sent events with HTTP commands over HTTP/1.1 and HTTP/2 (plain and TLS). A binary sound message means the same as its JSON form. |
| REQ-SERVE-002 | A whole dictation (sound, cut, phrase, stop, finished) runs end to end through the `shruti-server` binary over WebSocket, gRPC and server-sent events. |
| REQ-SERVE-003 | A client whose connection dropped attaches again after the last event it has and gets exactly the events after it: over WebSocket and gRPC with `receivedSeq`, over server-sent events with `Last-Event-ID` on the same session. |
| REQ-SERVE-004 | One listener serves HTTP/1.1 and HTTP/2 on one port, plain (h2c) and over TLS (rustls, ALPN `h2` and `http/1.1`). |
| REQ-SERVE-005 | Nobody gets in by default: without an `[authorise]` section every hello and `Describe` is refused. A token gives its principal's roles only; `allow-local` lets in loopback callers only; tokens never appear in `Debug` forms or logs. |
| REQ-SERVE-006 | The hub's calls run on the blocking pool, never on the async workers; the writer of a session is woken by the session's `on_ready`, nothing polls; a client that does not take its messages within the send limit is dropped, and the dictation and the other sessions do not wait. |
| REQ-SERVE-007 | The config file is checked as a whole (`--check-config`): every problem is named at once, unknown keys are refused, and no secret is shown. Secrets come from environment variables the file names; the library reads no environment. |
| REQ-SERVE-008 | The gRPC form maps every value of the hub's messages, every place of an item (field, not placed, instruction) included; the JSON form is `shruti-json`'s, shared with the WebAssembly package. The binary's log holds no heard text, token or principal. |
| REQ-SERVE-010 | Long polling over plain HTTP (`GET …/events?after=<seq>&wait=<s>`, at most 30 s) keeps the contract suite over HTTP/1.1 and HTTP/2; a client whose `after` is not the last event handed out (a lost response) gets the session attached again after it, so no event is lost or doubled. |
| REQ-SERVE-011 | A speaker that resumes while one of its commands still runs is not refused: the HTTP session holds its link during a command, and the hub lets the same caller resume as speaker. |
| REQ-SERVE-012 | The console page at `/` is one self-contained page (no CDN, a strict content security policy), served only when the config turns it on; it is on by default only with `allow-local`. |
| REQ-SERVE-013 | `GET /healthz` answers while the process runs and `GET /readyz` once the recognisers are loaded and no journal write has failed; neither needs a caller or gives any detail. |
| REQ-SERVE-014 | `shruti-server --demo` runs a whole server on this computer with nothing to set up (allow-local, scripted words, the rule placer, a memory journal, the console) and logs its URL. |
| REQ-SERVE-015 | Profiles may place by rules (on this computer; the default when their settings place) or by an AI placer (`anthropic` or `openai`, with the rule placer behind it on request); the start log says whether heard words leave this computer, and never shows a key. |
| REQ-SERVE-016 | The gRPC reflection service lists and describes the `Hub` service, so tools need no proto file. |
| REQ-SERVE-017 | A hello may name the person a service acts for (`onBehalfOf` in JSON, `on_behalf_of` in gRPC); only tokens whose roles include `delegate` may do so. |
| REQ-SERVE-018 | A whole dictation through the binary with the memory journal writes no file anywhere (not in its working folder, home or temporary folders), and its log holds no heard word, token or principal. |
| REQ-SERVE-009 | On SIGTERM or Ctrl-C the binary stops accepting, ends every stream, gives open connections their grace period, and exits with 0. |
| REQ-SERVE-019 | A recogniser of `kind = "http-json"` in the config file becomes an `HttpJsonRecogniser`: body, language, key header and prefix, fixed fields per recogniser and per language, word list and answer paths as the file says; the key comes from the environment variable it names; a setting it cannot send is a problem of the config, naming the setting and never a secret. |
| REQ-SERVE-020 | Under `allow-local` every request must name a loopback host (`localhost`, `127.0.0.1` or `[::1]`, any port) in its `Host` (or HTTP/2 authority); another is refused with 403, so a page elsewhere cannot reach the server through a name that points here. |
| REQ-SERVE-021 | A WebSocket upgrade that carries an `Origin` is refused with 403 unless the origin is the server's own (the host and port the request names) or listed in the host's allowed origins; under `allow-local` this check always applies, otherwise only when the host lists origins. An upgrade without an `Origin` is not a browser's and passes. |
| REQ-SERVE-023 | A connection with no request, stream or WebSocket under way for the idle time (default 60 s) is closed, over HTTP/1.1 and HTTP/2 alike (HTTP/2 pings do not count); a stream of server-sent events, a long poll, a gRPC stream or a WebSocket keeps its connection. |
| REQ-SERVE-024 | One peer address may hold at most `connections_per_peer_max` connections at once (default 256); a further one is closed as soon as it is accepted, and a closed one gives its place back. |
| REQ-SERVE-025 | An unknown caller holds nothing: a WebSocket upgrade is refused with 401 before the upgrade, a gRPC session with `UNAUTHENTICATED` before its hello is read, and `POST /v1/sessions` with 403 before its body is read. |
| REQ-SERVE-026 | The server pings every WebSocket (default every 30 s); a socket that sent nothing, not even the answer to the last ping, by the next ping is closed (1001), and its client detached. |
| REQ-SERVE-028 | The `Authorization` scheme `Bearer` is read in any case. |
| REQ-SERVE-029 | Only taken cuts are timed for `cut_to_phrase`: a cut not allowed, refused, sent again or sent to a session that ended is forgotten at once. |
| REQ-SERVE-030 | `GET /metrics` on the main listener is for principals with the role `metrics` only (every caller on this computer under `allow-local`); a `metrics_address` listener of its own needs no caller. |
| REQ-SERVE-031 | An HTTP recogniser's `Idempotency-Key` begins with a hash of the dictation's id (16 hexadecimal digits, the same after a restart), never the id itself. |
| REQ-SERVE-032 | The console's content security policy names its inline scripts by their SHA-256 hashes, worked out from the page the binary carries; `script-src` holds no `'unsafe-inline'`. |
| REQ-SERVE-033 | A stream's pump stops as soon as its client's connection is gone; an HTTP session is dropped after the idle time with no request, poll or message written to its stream (a polling client keeps it only by polling), which detaches its client, so the dictation of a client that dropped its stream or stopped polling expires and frees its room. |
| REQ-SERVE-034 | An HTTP session keeps the whole caller of its hello, the person a service acts for included: a resume attaches again as that caller, so revoking the person after a resume ends the session. |
| REQ-SERVE-035 | A resume (`Last-Event-ID`, or a poll whose `after` was not handed out) that the hub refuses or that breaks ends the HTTP session, with the refusal's status (403, 404, 409 or 503); its place in the table is free at once and later requests on it get 404. |
| REQ-SERVE-036 | An HTTP session has one stream at a time: a new stream (server-sent events or polling) stops the old one's pump before it starts, under the session's stream lock, so of several opened at once only the last stays open. |
| REQ-SERVE-037 | A snapshot sent over server-sent events carries its `latestSeq` as the event's `id`, so a client that resumes after it uses `Last-Event-ID` as with any event. |
| REQ-SERVE-040 | The JavaScript client counts a connection as up only once the server answered it (a welcome, or the stream's first `200`); the pause between attempts grows until a welcome arrives, so a session that cannot come back is never retried in a tight loop. |
| REQ-SERVE-041 | When the server no longer knows the client's HTTP session (404 on its stream, poll or a command), the JavaScript client opens a fresh session that attaches after the last event it has, once, and carries `onBehalfOf` over; a refusal that may pass (`speakerPresent`, `overLimit`, `noId`, `journalFailed`) is tried again after the pause, any other ends the session. |
| REQ-SERVE-042 | A recogniser of `kind = "setu"` routes between other recognisers of the file, named by language in `order` (with `*` for any other language), with optional `hedge_ms`, `open_after`, `cool_down_seconds` `keyterms_max`, `daily_seconds` per member and `tenant_daily_seconds` (one spend book shared by every dictation's router, the tenant taken from the dictation's owner; seconds sent per member in `shruti_sound_sent_ms_total`); an order naming an unknown recogniser or a router, or lacking `*`, is a named problem. | `a_setu_recogniser_routes_between_the_recognisers_of_the_file` |
| REQ-SERVE-043 | The live pass has a kill switch (`POST /v1/admin/live` with `{"on": false}`): while it is off nothing more is sent to the live recogniser for any dictation, which answers `BudgetSpent` at once; the record path is never touched; `{"on": true}` starts it again. | `the_live_kill_switch_stops_sending_at_once_and_starts_again` |
| REQ-SERVE-044 | Setu's providers are recognisers of the file: `kind = "scribe"`, `"deepgram"` and `"openrouter"` (with `mode` `chat` or `transcription` and a `model`), each with its key read from `key_env`; a missing key or a bad setting is a named problem that never shows the key. | `setu_providers_are_recognisers_of_the_file_with_keys_from_the_environment` |
| REQ-SERVE-045 | When the live recogniser is a streamer (`kind = "scribe-realtime"` or `"soniox"`), each frame of sound a dictation takes for its open part goes to a `LiveFeed` as it arrives (a push never waits), the core's readings of live words are answered from the feed's text, and the client gets them as live words (settled and moving) while the part is open, before its cut; a cut lets the part's stream go and the next part opens its own; streams opened, streams failed and sound dropped from the live pass are counted (`shruti_live_streams_opened_total`, `shruti_live_stream_failures_total`, `shruti_live_dropped_ms_total`). | `live_words_from_a_streamer_reach_the_client_while_the_part_is_open` |
| REQ-SERVE-046 | Nothing of the record path waits on a streamer: a stream that never answers and would take long to finish does not delay the part's phrase at its cut. | `a_stalled_streamer_never_delays_the_parts_phrase` |
| REQ-SERVE-047 | The live kill switch stops a streamer too: while it is off no more sound is pushed to any stream and no live words are read; the record path goes on. | `the_kill_switch_stops_a_streamers_pushes_and_live_words_at_once` |
| REQ-SERVE-048 | A streamer is a recogniser of the file for live words only: it must say `live = true`, takes `key_env` (a key not set is a named problem that never shows the key), and optional `model`, `address`, `keyterms_max`, `daily_seconds` and `tenant_daily_seconds`; a profile or a Setu router that names it is a named problem; with it the dictations' worlds have a streamed live pass and no batch live recogniser. | `a_streamer_is_a_recogniser_of_the_file_for_live_words_only` |
| REQ-SERVE-049 | A streamer's daily budget (`daily_seconds`, `tenant_daily_seconds`, one spend book for every dictation) holds its live pass: once a dictation's sound would go over it, nothing more is streamed for that dictation and it gets no live words, while its phrases still come. | `a_spent_live_budget_stops_the_live_words_and_the_phrases_still_come` |
| REQ-SERVE-050 | Every phrase event of a part the hub heard carries `soundSha256`: the lowercase hexadecimal SHA-256 of the part's samples as heard, as 16-bit little-endian bytes in order with no header, so the same samples give the same digest in any dictation (a part sent again after a re-home); forwarded sound says the same digest in `Shruti-Sound-Sha256`, while `Shruti-Sha256` stays the digest of the whole WAV body. A cut sent again keeps the digest the hub has. |
| REQ-SERVE-051 | A cut may say `rehomedFrom: { dictationId, part }`, where a part moved by a re-home was first cut; it comes back in that part's phrase event. One that is not an object of those two keys, with a dictation id (1 to 64 letters, digits, `-` or `_`) and a part number (0 to 4294967295), is refused by name (`message.command.rehomedFrom`, `.dictationId`, `.part`), and the engine never sees it. |
| REQ-SERVE-052 | The committer's pull (`GET /v1/admin/commits`) carries a phrase's `soundSha256` and `rehomedFrom` (with `label` and `saidAtMs`) as the sessions' phrase events do. |
| REQ-SERVE-053 | When shruti-browser re-homes, the cut of every part it moves says `rehomedFrom`: the dictation and part where that part was first cut, kept in the journal row so it survives a reload and a second re-home (which keeps the first origin); a part first cut in the dictation it is sent to never says it. |
| REQ-SERVE-054 | With `skip_silent = true` on a `setu` recogniser (off unless set), a part with no speech-like sound (fewer than one 20 ms frame in twenty with a mean sample size of 200 or more) is never sent to a recogniser: it is answered empty at once, so the core ends it as silence, or as not understood when the client heard a voice in it, and the hearing is counted as `silentSkipped`. Quiet real speech is still heard. | `a_part_without_speech_like_sound_is_never_sent_to_the_recogniser` |
| REQ-SERVE-055 | A speaker may report parts it lost on its own device before the hub had them: `{ kind: "lostOnDevice", part, last, why, bytes? }` (`why` `keyLost` or `evicted`, at most 100000 parts) over WebSocket and HTTP. The hub answers it itself (`taken`; `notAllowed` for a session that is not the speaker), never passes it to the engine, refuses a bad one by name (`message.command.part`, `.last`, `.why`, `.bytes` or an unknown key), and keeps it, bounded, for the committer's pull, which gives each report once as `{ kind: "lostOnDevice", dictationId, tenant, onBehalfOf, part, last, why, bytes }`. |
| REQ-SERVE-056 | A `discard` may say the part's range and why: `partStart` and `length` (whole numbers, `length` above 0, `partStart + length` within u64) and `why` (`silent` or `short`). The hub takes them off before the engine reads the command, refuses a bad one with 400 by name (`message.command.partStart`, `.length`, `.why`), and adds them to the part's `discarded` event for every session and to that event in the committer's pull; a bare `{ kind: "discard", part }` still works, its event saying none of them. | `a_discarded_part_carries_its_range_and_why_to_the_client_and_the_committer` |
| REQ-SERVE-057 | A part whose cut said `voiced: false` is heard with no word list, neither the profile's nor the host's key terms, whatever its loudness; quiet speech with a voice keeps its list. A profile's settings may say `hearUnvoiced = "ask"` (the default: heard as said) or `"skip"` (no recogniser asked); any other value is refused by name (`profiles.<name>.settings.hearUnvoiced`). Silence reaches the session and the committer's pull as `notHeard` with the reason `unvoiced` and the part's `start` and `length`, never as a phrase; words written for such a part come as a phrase with `fromUnvoiced: true`. | `silence_ends_as_not_heard_unvoiced_and_words_for_it_are_marked`, `a_part_without_a_voice_is_heard_with_no_word_list_however_loud` |
| REQ-SERVE-058 | On `SIGTERM` or `SIGINT`, or `POST /v1/admin/drain` (admin token and peer checked; optional `{ graceMs }`, at most 10 minutes; 202), the server drains: `/readyz` answers 503 at once while `/healthz` stays 200; a new session or dictation is refused as `draining` with `retryAfterMs` (WebSocket and gRPC refusal, HTTP 503 with `Retry-After`, the admin open 503); every session gets `goAway { retryAfterMs }` as its last message before its socket, stream or poll ends (WebSocket closes with 1012 after it); hearings under way get `[server] drain_grace_seconds` (default 20) to end and be journalled; then the listeners stop, the journal is held a moment and the process ends with 0. `shruti_draining` is 1 from the drain's start and `shruti_drain_seconds` holds the last drain's time. |
| REQ-SERVE-059 | A start rebuilds every dictation from its journal before it listens and logs the counts with the time it took (`journal rebuilt= … ms=`); `shruti_ready_seconds` and `ready ms=` say the time from the start to ready. After a drain and a restart a client attaching with the last event it had gets exactly the events after it, the speaker is told to send again from the first part without its phrase, and a part sent again is heard once: one phrase per part. Twenty dictations are rebuilt and ready within 5 s. |
| REQ-SERVE-060 | A second `SIGTERM` or `SIGINT` while the server drains ends it at once (exit 0) with its journal held, so no record is cut short; the next start rebuilds every dictation, none broken. |
| REQ-SERVE-061 | A speaker's hello may say `handsOver: true` (open and attach; off unless said, refused when not a boolean); the hub's `handingOver` is `{ kind: "handingOver", waitMs }`. A session's first message is its welcome on every transport: the link waits for it (at most the handover wait and two seconds), so an HTTP session's response carries the welcome of a speaker that waited for a handover. |
| REQ-SERVE-062 | The gRPC hello carries the optional `hands_over` (off unless set) and `traceparent` (kept as the dictation's trace when it fits, ignored when not), as the WebSocket hello's `handsOver` and `traceparent`; the server envelope carries `HandingOver { wait_ms }`. Clients that send neither field, and read no `HandingOver`, work as before. |
| REQ-SERVE-063 | A restart on the file journal keeps the host's view of a dictation: the admin list shows the profile, `onBehalfOf`, `tenant` and `label` it was opened with and its `ackedSeq`; every commit pulled, from before the restart and after, names its `tenant` and `onBehalfOf`, and the pull goes on after the last ack. Grants given with `POST /v1/admin/grants` and taken back with `DELETE` since the open are noted on the dictation (`grant:<person>` with the roles and `untilMs`) before the answer and given back to the hooks at the start, so a grant still answers before the authorise hook, and a grant taken back still refuses; a note that could not be kept is a 503. The trace a session came with (`traceparent`) is noted too and comes back with the commits after a restart. |
| REQ-SERVE-064 | A waiting `GET /v1/admin/commits?waitMs=` wakes as soon as any dictation journals new events, also one opened after the pull began, and answers with them; it looks again every 200 ms for reports that come without news. The first phrase of a dictation is in the answer at once, even while its next part is being heard. |

# Requirements of shruti-browser's device journal (Sanchay)

## Keys
| Id | Requirement |
|---|---|
| REQ-SANCHAY-001 | Each recording (dictation) has its own AES-GCM key, made at its first row; every sound row is sealed under it with a fresh random 96-bit nonce (none repeats over 10000 rows), binding the row's format, owner, dictation, part, offset, kind and key id, so a row moved to another place or key does not open. The recording key is kept only wrapped. |
| REQ-SANCHAY-002 | Each recording key is wrapped by the person's wrapping key on this device: a non-extractable AES-GCM CryptoKey (wrapKey and unwrapKey only), made at first use and kept in IndexedDB, bound to the person id the app gives. Another person on the same device gets another wrapping key and never reads, sends or is told of the first person's rows. |
| REQ-SANCHAY-003 | `rotateKey()` makes new recordings use a new wrapping key; rows sealed before stay readable, never sealed again, until they are sent; then they, their recording key, and the retired wrapping key once no recording key uses it, are deleted. |
| REQ-SANCHAY-004 | `signOut()` deletes the person's wrapping and recording keys only when no row of theirs is left unsent (sound waiting in memory counts); otherwise it is refused with `unsentKept` and `{ dictations, parts, bytes }`. `signOut({ discard: true })` deletes their rows now, reported as `discarded`, then their keys; another person's keys stay. |
| REQ-SANCHAY-005 | When a recording's rows can no longer be opened (its wrapping or recording key gone, an unwrap that fails), found at start or on a resend, the app is told `keyLost { dictationId, parts, bytes }` once, a report per run of parts is kept and sent to the hub as `lostOnDevice` through the speaker session until the hub takes it, and the unreadable rows (with their parts' cuts) are removed only after the report is kept; nothing of a lost part is sent. |
| REQ-SANCHAY-006 | Rows of the first format (sealed under the host key, before Sanchay) are read with the host key when it is given, sent and deleted, never sealed again; a recording may go on in the new format beside them. Without the host key they are reported as `keyLost`, never lost silently. |

## Room on the device
| Id | Requirement |
|---|---|
| REQ-SANCHAY-007 | The room for kept sound has a soft cap (default 70% of the browser's quota, or `softBytes`) and a hard cap (`hardBytes`, default 90%), checked against `navigator.storage.estimate()` on a schedule and before each new recording, with bytes written and freed counted in between. At the soft cap the app is told `quotaLow` and a new recording is refused with `quotaFull`; a recording under way goes on until the hard cap, then is told `quotaFull` and its capture pauses at its exact sample with every sample taken kept and sent (nothing dropped); once room frees the speaking tab is asked to go on. Unconfirmed rows are never evicted to make room. |
| REQ-SANCHAY-008 | Sanchay keeps a marker apart from its rows (a database of its own) naming the dictations with rows on the device, named only after their first row is kept and let go before their last row goes; at the next start a dictation the marker names with no row left (or a database that is new while the marker names some) is told once as `evicted { whole, dictations }`. Rows sent and deleted never look evicted. |
| REQ-SANCHAY-009 | Storage that will not outlive the session (persistence refused and a quota under 300 MB) is told once as `ephemeralStorage`; recording still works. |
| REQ-SANCHAY-010 | Sanchay is importable on its own as the package's `/sanchay` subpath, with its types. |
| REQ-SANCHAY-011 | The journal's size and age limits (`bytesMax`, `ageMaxMs`) are none unless the host gives them: then no unconfirmed row is ever dropped for room or age, and the quota governs (a full journal pauses speech, never drops). Given, they drop the oldest with a report, as before. | `with no size or age limit given, no unconfirmed row is ever dropped for room or age` |
| REQ-SANCHAY-012 | Under the cutting rule `voicedRule: "share"`, a part the cutter judges silent is discarded on the device (only the word "discard" is sent, never a hearing), its samples counted as `silentSamples`, not sent; under the default rule `"any"` silence is cut and sent as before. | `under voicedRule share a silent stretch is discarded on the device; under any it is sent` |
| REQ-SANCHAY-013 | Every discard shruti-browser sends says the part's `partStart`, `length` and `why`: `silent` for a part judged silent under `voicedRule: "share"`, `short` for a tail too short to hold words. Under `"share"` the cut parts and the discarded ranges, in part order, cover every captured sample with no gap and no overlap. The range and why are kept in the discard's journal row, so a discard sent again after a reconnect, a reload or a re-home says the same (shifted by a re-home like any row). | `under voicedRule share every silent part's discard says its range and why, and the parts tile the capture` |
| REQ-SANCHAY-014 | On `goAway { retryAfterMs }` (a hub draining before a restart) the client comes back to the same URL after `retryAfterMs` and attaches after the last event it has; a `draining` refusal meanwhile waits `retryAfterMs` again. Neither counts as a failure (the pause between failed attempts does not grow; `failures` stays 0), the device journal keeps every unconfirmed part and sends it again, and every part reaches the hub once. | `on goAway the client comes back after retryAfterMs without a failure, and the device journal loses nothing` |
| REQ-SANCHAY-015 | A speaker session of shruti-browser says `handsOver` (option `handOver`, default true; the client sends it again on every reconnect). On `handingOver` the capture stops (the tab shows replaced), what the journal keeps that the hub has not finished is sent, and once the hub has answered all of it the browser attaches as an editor and leaves its speaker session. Replaced before it could (`replaced`), a browser that keeps rows of the dictation attaches again as the speaker with its lease, so the hub takes what it holds for it. |
| REQ-SANCHAY-016 | While a speaker tab's capture flows (a frame came, and no `micLost` mark, muted or ended track, or stopped audio context since), the worker looks every 50 ms: no frame for 250 ms counts the tab as gone even while it holds its Web Lock: the dictation pauses at its exact sample and every other tab sees `speakerGone` and may take over (a soft gone, see `REQ-SANCHAY-018`). A capture that has not flowed yet, a fed recording and a pause are never judged so; a look that comes more than 200 ms late (the worker stalled, its timers clamped, the machine asleep) judges no capture for the heartbeat's span (3 s). |
| REQ-SANCHAY-018 | A soft gone never tells the tab to stop its capture and keeps its locks. Frames of that capture coming back before the heartbeat (3 s), with no other tab, worker or device having taken the speaker, resume the dictation by themselves: its next part starts at the very next sample (nothing lost, nothing padded), the hub is told to unpause and the state is speaking again. Another speaker meanwhile makes the returning tab `replaced` and its capture is told to stop; only the heartbeat, a freed lock, another speaker, another dictation asking for the microphone (given at once, never `micElsewhere`) or a stop end a stalled capture for good. |
| REQ-SANCHAY-017 | shruti-browser's option `discardRanges` (default true) sends each discard with its `partStart`, `length` and `why`; with `false` (for hubs before 1.1.0-rc.8, which refuse them) a discard says `{ kind: "discard", part }` only, live and when the journal sends it again. |

## Ison's capture marks (npm/shruti-browser, the hub's `segment`)
| Id | Requirement |
|---|---|
| REQ-ISON-001 | When the capture marks `deviceChange` (another device, or a new sample rate) or `micLost` at a sample, shruti-browser cuts the open part at that exact sample, and the next part starts at the very next captured sample with the next part number: nothing padded, no part number skipped, no part holding sound from both sides. That part's cut or discard says `segment: { after: "deviceChange", sampleRate }` or `{ after: "micLost", why }`. While the microphone is lost the speaking state says `micLost` (its why) until sound comes again. |
| REQ-ISON-002 | When the capture marks a `gap` of `samples` lost samples, shruti-browser cuts the open part at the mark, leaves the next part number for the lost samples and never sends it, and starts the following part `samples` after the mark, saying `segment: { after: "gap", why, samples }`; only captured samples are taken. Segment ends with no sample between them are told once on the next part: a gap is never hidden by a later mark, and the samples of two gaps add up. |
| REQ-ISON-003 | shruti-browser's option `segmentMarks` (default true) puts `segment` on cuts and discards; with `false` (for hubs older than this release) none is sent, and the parts are still cut at the marks and a gap still leaves its part unsent. |
| REQ-ISON-004 | A `cut` or `discard` may say `segment: { after, why?, samples?, sampleRate? }` (`after` one of `deviceChange`, `micLost`, `gap`; `why` 1 to 32 ASCII letters; `samples` above 0; `sampleRate` 0 to 768000; no other key). The hub takes it off before the engine reads the command, refuses a bad one by name, and adds it to the part's phrase, `notHeard` or `discarded` event for every session and the committer. shruti-browser keeps a discard's segment in its journal row and sends it again the same after a reconnect. |
| REQ-ISON-005 | Ison's `processing`, `processingForced` and `hint` marks reach every tab of the dictation (`onCaptureMark`) as Ison sent them; a forced setting shows in the speaking state as `processingForced` until the next device change. A hint (`clipping`, `tooQuiet`, `noWakeLock`) never cuts and never reaches the hub. |
| REQ-ISON-006 | With Ison 1.3 (frames without `segment`, no marks) shruti-browser behaves as before: a track's end stops the capture. With Ison 1.4 a track's end does not: Ison ends the capture itself (`end`), or keeps it open for `switchTrack`. |
| REQ-ISON-007 | Maya's scenarios S17 (a microphone lost mid-part), S18 (a device change with a rate change) and S19 (a dropped-quantum gap) run on both hubs through an Ison 1.4-style capture: the open part ends at the mark's exact sample, the next part starts at the right sample with the right number and says its `segment` (on its command and the hub's event), and a gap is reported `missing` exactly (its part, ending where the next part starts) with no sound sent for it; the sample accounting then allows exactly the reported losses and no other. A silent splice or silent padding is red. |
| REQ-ISON-008 | `openShrutiBrowser` passes every documented worker option to the worker in its `init` (`segmentMarks`, `discardRanges`, `shedPreviewsAtBuffers` among them), and the worker gives each to the Coordinator: with `segmentMarks: false` a cut after a capture mark carries no `segment`. |

## Bundlers and Content-Security-Policy (npm/shruti-browser)
| Id | Requirement |
|---|---|
| REQ-BUNDLE-001 | With no `workerUrl`, `openShrutiBrowser` makes its worker with `new SharedWorker(new URL("./src/worker.js", import.meta.url), { type: "module", name: "symlab-shruti-v1" })`, or where there is no SharedWorker with `new Worker(new URL("./src/worker.js", import.meta.url), { type: "module" })`, each written out inside the call with literal options, so Vite and webpack 5 bundle the worker with its imports. The shared worker's name is fixed: it changes with the journal's schema only, never with a build or deploy. |
| REQ-BUNDLE-002 | `workerUrl` (a string or a `URL`) still chooses the worker, shared (under the same name) or dedicated. |
| REQ-BUNDLE-003 | Nothing in the package makes an inline, `blob:` or `data:` script, and nothing evaluates a string as code. |
| REQ-BUNDLE-004 | The package exports the worker as `@fhr-den/symlab-shruti-browser/worker` (and, as before, `./worker.js`) and publishes it; every import the worker makes, followed through its files, is a file of the package or a declared dependency or peer, so a bundler resolves it. |
| REQ-BUNDLE-005 | A page that imports shruti-browser and Ison with no worker or worklet URL, built with `vite build` (no config) and served with `default-src 'self'; script-src 'self'; worker-src 'self'; connect-src 'self' ws: wss:; media-src 'self' blob:`, runs in Chromium with a fake microphone with no violation (no `securitypolicyviolation` event, no report, no console error), for the shared worker and for the dedicated worker: Ison's worklet and worker load, its frames reach the page, shruti-browser's worker starts, takes Ison's sink, and sends a part the demo hub hears. A control page's deliberate violation is seen. The built page has no inline script and no `blob:` or `data:` worker. |

## Sankshep in the browser, Maya and the gate (npm)
| Id | Requirement |
|---|---|
| REQ-SANKSHEP-030 | shruti-browser's option `sankshep` is off by default. A part goes as Sankshep only when the option is on, the current session's welcome said `sankshep: true`, and Ison said at the capture's start that it can encode (its `sankshep` mark with `codec: "opus"`); otherwise Ison is never asked to encode and every part goes as PCM. |
| REQ-SANKSHEP-031 | A Sankshep part is chosen at its first sample and never switched mid-part. Its samples are kept in the device journal as PCM rows as they come but not sent live; at its cut Ison's capture worker is asked (over the capture port) to encode the whole part, the packets are kept in one sealed `sankshep` row beside the PCM rows, and the part's sound goes whole (`codec: "opus"`, `samples`, `preSkip`, base64 `packets`) before its cut, with nothing later overtaking it. The last part at a stop goes as PCM (Ison answers nothing after its end). |
| REQ-SANKSHEP-032 | A part is sent one way only: as Sankshep or as its PCM, never both, live or from the journal. |
| REQ-SANKSHEP-033 | After a reconnect a kept Sankshep part is sent again exactly as it was kept (the same packets) while the hub takes Sankshep, and its PCM rows stay on the device. |
| REQ-SANKSHEP-034 | When Ison answers `codec: "pcm"` for a part, or no answer comes within `encodeTimeoutMs`, the part's PCM is sent, whole and once, then its cut. |
| REQ-SANKSHEP-035 | When the hub answers a Sankshep sound `refused` with rule `sankshep not decoded`, the part's PCM is sent instead (from memory, or from the journal's PCM rows), and the dictation sends no more Sankshep parts. |
| REQ-SANKSHEP-036 | A re-home moves a part's `sankshep` row with its packets, renumbered and sealed again under the new place, like the part's other rows. |
| REQ-SANKSHEP-037 | The default policy chooses Sankshep for a part when the link is weak (down, 16 or more sends out, or back within 30 s) or the sound of unfinished parts reaches `backlogMs` (default 10000), else PCM; `force` and `weakLink: false` override it. Packets pack into a journal row and unpack exactly. |
| REQ-SANKSHEP-040 | The gate tool `sankshep-gate` encodes each WAV clip with ffmpeg (libopus, mono, 16 kHz, 20 ms frames) at each bitrate, decodes it back with libopus, has the given recogniser command hear the original and each copy, and scores all with Tula against the references: per clip and overall WER, CER and key-term recall, and each bitrate's rise against PCM in percentage points; it passes (exit 0) when no bitrate raises the overall WER by more than `--max-wer-rise` (default 0.5 pp) and none lowers key-term recall. |
| REQ-SANKSHEP-041 | The gate fails (exit 1) and names each bitrate and reason when the WER rises past the bound or key-term recall drops. |
| REQ-SANKSHEP-042 | The gate's rises are absolute percentage points against the PCM transcripts of the same clips. |
| REQ-SANKSHEP-043 | A usage error or a failing tool (ffmpeg, the recogniser) exits with 2. The gate keeps no clip in the repository and its tests call no provider. |
| REQ-SANKSHEP-044 | Maya's fake decoder speaks the hub's decoder sidecar protocol: a JSON hello, then per request the decoded samples from `pre_skip` on, exactly `samples` of them, or a refusal when the packets do not hold that many; it exits when its input ends. |
| REQ-SANKSHEP-045 | Maya's S20 runs on both hubs with Sankshep on: every part goes as Sankshep (the fake codec), through a short network drop (a reconnect) and an outage past the dictation's expiry (a re-home); the hub takes the Sankshep parts, they reach the new dictation, and the sample accounting finds nothing lost. |

# Requirements of shruti-native

## The supervised worker
| Id | Requirement |
|---|---|
| REQ-NATIVE-001 | A job the worker protocol cannot carry (a body over 32 MiB) is answered `Refused` at once, before anything is sent and without waiting for its budget; the worker stays. |
| REQ-NATIVE-002 | Stretches of speech a worker returns are checked against the clip: each within its length, not ending before it starts, in order; any other answer is `Broken` and the worker is replaced. |
| REQ-NATIVE-003 | A worker killed because a job outlasted its budget is replaced without using up the restart budget, and counted as a timeout apart from crashes; crashes, broken answers and starts that never become ready still use it up. |
| REQ-NATIVE-004 | An engine whose model hears one language serves only that language unless `--languages` says otherwise: `moonshine-tflite` and sherpa-onnx `moonshine` serve `en` by default; a job in another language is refused by the engine. |

## The LiteRT (TensorFlow Lite) engine (feature `tflite`)
| Id | Requirement |
|---|---|
| REQ-TFLITE-001 | The LiteRT library is loaded when the worker starts, from the file `--library` names; nothing of LiteRT is built. A missing file, a file that is not the library, a library without a function the engine calls, a model LiteRT refuses, or a model whose signatures lack the inputs and outputs the engine needs (types and fixed shapes), has more than 64 signatures, inputs or outputs, or has a strided (not dense) tensor is a load error: the worker exits with code 2 and the host answers `Unavailable`, never a crash of the host. |
| REQ-TFLITE-002 | An empty clip, a clip at a sample rate other than 16 kHz, or a language the worker does not serve is refused by the engine before anything reaches the runtime; the host refuses an empty clip as `EmptyClip` before it is sent. |
| REQ-TFLITE-003 | Moonshine tiny on LiteRT, in the supervised worker, hears the test speech and keeps the recogniser contract (`contract::check`); a worker killed from outside fails its job and is replaced, and the next clip is heard. |
| REQ-TFLITE-004 | Text is made from the model's own vocabulary file: pieces are joined, the word mark becomes a space, byte pieces become their bytes as UTF-8, special and unknown tokens are left out (special: marked so in `added_tokens`, or any vocabulary entry written as a tag such as `<unk>`, `<s>`, `</s>`, `<pad>`), and one leading space is taken off. Bytes that are not UTF-8 fail the job (`Error`), never a replacement character. |
| REQ-TFLITE-005 | Sound longer than the model's 5 s window is heard in consecutive windows, each sample at most once, at most 63 tokens a window, so every hearing ends, also on silence and noise; a window that reaches 63 tokens without the end token fails the job (`Error`), so the core asks the next recogniser. |
| REQ-TFLITE-006 | A window is cut at the quietest 20 ms frame within the last second before its 5 s boundary (energy in whole numbers); a tail window shorter than 0.5 s is dropped when it is near-silent (mean square below 10,000, about -50 dB of full scale) and heard otherwise. |
| REQ-TFLITE-007 | The engine uses no float arithmetic beyond turning samples into floats (DEV-002): the next token is chosen by comparing the scores' bits as whole numbers, and a score that is not a number never wins. |

# Requirements of the monitoring numbers

| Id | Requirement |
|---|---|
| REQ-METRICS-001 | The server counts, as a dictation runs: dictations open, sessions by role, steps, events by kind, phrases, parts not heard by reason, hearings by recogniser and outcome, the engine's faults with a recogniser by recogniser, kind and why, placements taken and refused by fault, words left not placed, questions asked and answered, sessions closed as too slow, journal appends and failures. |
| REQ-METRICS-002 | Two latency histograms in milliseconds with fixed buckets: from a cut to its phrase (or not-heard), and from a hearing wish to its answer, by recogniser; buckets are cumulative and `+Inf` holds every observation. |
| REQ-METRICS-003 | Live-word flicker is counted: live words already shown for a part that are not the start of the words shown next. Only hashes of words are kept to see it. |
| REQ-METRICS-004 | The numbers are served as `GET /metrics` in the Prometheus text format, to a known caller only, or on a listener of their own (`metrics_address`), and as an in-process snapshot from the same list. No heard text, sound, token or principal ever appears in them; label values are names of roles, kinds, faults and recognisers from the settings. |

# Requirements of Nadi, the telemetry

Correlation, the device's stats, the budgets as metrics, alerts and an optional export. See
[nadi.md](nadi.md).

| Id | Requirement |
|---|---|
| REQ-NADI-001 | A hello may carry a W3C `traceparent` (or, over HTTP, the `traceparent` header of `POST /v1/sessions`); a value that does not fit the W3C form is ignored and never refuses the hello. The hub keeps it per dictation, bounded, and derives its own span (the same trace id and flags, a parent id hashed from the browser's, the same on every run); it sends that span as the `traceparent` header to the host's vocabulary hook and sound sink, and gives it as `traceparent` on every commit of the dictation in the committer's pull. |
| REQ-NADI-002 | A speaker may send `{ kind: "stats", seq, ... }` over its own session (WebSocket or HTTP): the hub answers it itself, `taken`, or `alreadyHad` for a `seq` at or below one already taken (counting nothing), `notAllowed` for any other role; the engine never sees it. Every field but `seq` is optional; an unknown key, a number that is not whole (or above 2^53 - 1), a `quota` other than `ok`, `quotaLow`, `quotaFull`, `unknown`, a `discarded` why other than `silent` or `short`, or more than 16 `resumedMs` is named as a problem. |
| REQ-NADI-003 | A taken report moves the metrics (click to first frame, stop to drained, resumed, long tasks, silent samples, discards, reconnects, catch-up; gauges of what devices heard from within 90 s keep, their quota states, longest task, largest heap and capture CPU) and is given once in the committer's pull as `{ kind: "deviceStats", dictationId, tenant, onBehalfOf, traceparent, stats }`, bounded. |
| REQ-NADI-004 | The budgets are histograms with fixed bucket bounds written in code, on the same exposition as every other number (`GET /metrics` and the snapshot). With `[nadi] site` set (1 to 64 letters, digits, `.`, `_`, `-`), every budget series carries `site`; no series carries a dictation, part, person or tenant. |
| REQ-NADI-005 | The hub measures: P2 from a part's first sound frame to its first live words; P3 from a part's cut to the committer's ack of its phrase; P4 from a speaker attached again to its first frame; P6 the samples of `missing` parts and of gaps in phrases and not-heards; P12 each sound frame's handling in microseconds; P13 from the start of a server that rebuilt dictations to its first resumed frame; P14 a withdrawn grant to its sessions ended; P17 live words shown and live words already shown that changed. |
| REQ-NADI-006 | The hub raises a typed alert when samples are missing (P6 above 0), when the committer reports a duplicate that got through (P7 above 0), or when P13 is above 5 s: one log line with the budget, value, limit, dictation and part; `shruti_alerts_total{budget}`; and `{ kind: "alert", budget, value, limit, dictationId, part, site }` once in a pull of every tenant, bounded. |
| REQ-NADI-007 | The OTLP export is off unless the config has `[nadi.otlp]`: then the metrics go every `every_seconds` (5 to 3600, default 30) as OTLP/HTTP JSON to `<endpoint>/v1/metrics` (counters as cumulative monotonic sums, gauges as gauges, histograms with their bounds), and with `traces = true` one span per heard part (cut to phrase, in the dictation's trace, with `dictationId` and `partSeq` only) to `<endpoint>/v1/traces`. A bad endpoint, interval or unset `token_env` is a named problem that never shows the token. |
| REQ-NADI-008 | An HTTP recogniser given a trace source (`set_trace`) sends each hearing's `traceparent` header from it, only when the value is a version-00 `traceparent`; with none it sends no such header. The server gives each dictation's HTTP recognisers the hub's span of its trace. |
| REQ-NADI-009 | With `nadi.traceparent` on, shruti-browser mints one W3C `traceparent` per dictation (random trace and parent ids, sampled) and sends it in every hello of that dictation, the client's own reconnects included; without it no hello carries one. |
| REQ-NADI-010 | With `nadi.stats` on, shruti-browser's speaker sends `stats` every 30 s and once at stop: click to first frame, stop to drained, kept parts and bytes, quota state, silent samples, discards by why, the page's long tasks over 50 ms and heap, reconnects and back-to-resumed times, each count since the report before and `seq` rising; without it none is sent. |
| REQ-NADI-011 | `POST /v1/admin/duplicates` with `{ refused, passed }` (whole numbers) counts the committer's duplicates (P7) and answers 204; any other key or value is refused with 400. |
| REQ-NADI-012 | P13 is timed only for the dictations the server rebuilt from its journal at its start: each one's first sound frame after its speaker attached again ends it, from the server's start, once. A speaker of any other dictation attaching again (a takeover, a tab or worker handed over, a resend), or a rebuilt dictation's later resumes, never times P13 nor raises its alert. |

# Requirements of shruti-bench

The quality bench: recorded test clips played through recognisers, measured per recogniser and
language. See [bench.md](bench.md).

| Id | Requirement |
|---|---|
| REQ-BENCH-001 | The manifest is read from TOML or JSON (by the file's extension) with unknown keys refused; each clip is a 16-bit PCM mono WAV file (8 to 192 kHz), its reference transcript and its language, and is changed to the rate its recogniser takes in whole numbers only; every problem of the manifest, its languages and its clips is named at once by its place, never with a word of a transcript. |
| REQ-BENCH-002 | Each hearing is aligned with its reference by the fewest substitutions, deletions and insertions of words, a dropped word counted as dropped where a substitution would cost the same, and words past the aligned limit counted as added or dropped; each kind is counted, and the word error rate is their sum per word said, in thousandths. |
| REQ-BENCH-003 | Before they are compared, both texts are put in the language's compared form: `shruti_core::normal_form` (lower case, no punctuation around a word) and `Language::compared_form` (equivalents joined); words of punctuation alone are left out. |
| REQ-BENCH-004 | Edits that touch a decisive word of the language (its decisive words and, unless turned off, every word with a digit) are counted again on their own: the decisive-word error rate per decisive word said, and decisive deletions (a dropped "not") as a number of their own. |
| REQ-BENCH-005 | Each hearing is timed on an injected clock; the mean and 95th percentile (nearest rank) of milliseconds of hearing per second of sound are reported over clips heard. Refusals, timeouts and other failures are counted apart, and a failed hearing counts every word said as deleted. |
| REQ-BENCH-006 | Recognisers come from the manifest: `shruti-native` workers by program, arguments and environment, and `shruti-hear`'s HTTP recogniser by address and model, its key from the environment variable the manifest names; only the binary reads the environment, and no key appears in a `Debug` form, a problem or the output. |
| REQ-BENCH-007 | The report has a row per recogniser and language, and per language an order from best to worst: fewest decisive deletions, then fewest decisive errors, then fewest decisive words added (which counts where no decisive word was said), then the lowest word error rate, then the fewest failures, then the fastest 95th percentile. |
| REQ-BENCH-008 | The binary writes a plain table to stdout and the JSON report to the file it is given; neither, nor any problem or `Debug` form, holds sound or text said or heard: only counts, times and the names of clips, languages and recognisers. |

# Requirements of shruti-hear's driver and contract

| Id | Requirement |
|---|---|
| REQ-HEAR-001 | The driver gives a placer the time the core still gives its wish (`Place::propose(dictation, wish, left)`), so a placer never answers later than the core waits. |
| REQ-HEAR-002 | The recogniser contract suite checks the keyed hearing (`hear_keyed`) as well: it hears the speech in time, and word times, when given, are one per word, never backwards, and inside the clip. |
| REQ-HEAR-003 | The driver passes a hearing wish's `voiced` on in its `Request` (with the wish's word list, empty for a part without a voice). With `World::hear_unvoiced` `Skip` a part without a voice is answered with empty text at once, no recogniser asked, and ends as silence; with `Ask` (the default) it is heard with no word list. |

# Requirements of the native Node.js package

| Id | Requirement |
|---|---|
| REQ-NODE-001 | `@fhr-den/symlab-shruti-node` has the same JavaScript API and the same `index.d.ts` as `@fhr-den/symlab-shruti`, so switching between them is one import: the tests of `npm/shruti` pass through both packages. |
| REQ-NODE-002 | The native addon (`crates/shruti-node`) and the WebAssembly module (`crates/shruti-wasm`) wrap one engine, `shruti-engine-json`: the same commands at the same moments give the same JSON from both, at every step, and the same wrong input throws an `Error` with the same message. |
| REQ-NODE-003 | The native package loads the prebuilt addon of its platform package on linux-x64-gnu, linux-arm64-gnu, win32-x64-msvc, darwin-x64 and darwin-arm64; anywhere else, or when that package is missing, it throws an `Error` that names the platform, each place it tried and why, and the WebAssembly package as the way out. |

## Cutting live sound (shruti-cut)

| ID | Requirement |
|---|---|
| REQ-CUT-001 | The same samples give the same cuts however they are split into pieces, and every sample belongs to exactly one part, the parts following on without a gap or an overlap. |
| REQ-CUT-002 | A part ends at `hard_max_ms` whatever is said; before that, once past `soft_max_ms`, at a pause that shrinks steadily from `breath_ms` to `gap_ms` by `hard_max_ms` (so a part ends at a gap between words rather than at the hard limit), or at a pause of `long_pause_ms` once past `min_part_ms`; never before `min_part_ms` except at the end of the sound. With `look_back_ms` set, a part that reaches `hard_max_ms` is cut instead at the end of the quietest frame within that much before it (the earliest of equals) that ends at least `look_back_margin_ms` (default 60, at most 1000) before it, and the frames after it begin the next part; when the margin leaves no frame (it is at least `look_back_ms`), every frame within `look_back_ms` is a candidate. Each cut says whether its part is voiced under the policy's `voiced_rule` (REQ-CUT-004), and a room alone is never a voice. |
| REQ-CUT-003 | The expected cuts of a set of sounds are kept in `crates/shruti-cut/tests/vectors.json`, written from the crate, so a port to another language is checked against the same cuts. |
| REQ-CUT-004 | Each cut gives `voiced_frames`, how many of its 20 ms frames the detector judged a voice, and `frames`, how many frames it has (a shorter last frame at the end of the sound counts as one); these counts are given under either rule. The policy's `voiced_rule` (JavaScript `voicedRule`) says when a cut is `voiced`: `"any"`, the default, when any one frame was a voice; `"share"`, exactly when it is speech-like, `voiced_frames * 20 >= frames` (at least one frame in twenty, the rule the hub uses for a near-silent clip). Under `"share"` a short word in a part of silence (300 ms in 1.5 s) is voiced; a few loud frames of the room in seconds of it are not. Under `"any"` the cuts are those of REQ-CUT-002 alone, silence included. |
| REQ-CUT-005 | Under `voiced_rule = "share"`, while the open part is not speech-like it is not cut at `min_part_ms`, `long_pause_ms` or a breath: it grows until a voice starts, and if at least `min_part_ms` of it lies before the voice's first frame less `lead_in_ms` (default 100, whole 20 ms frames, at most 500 and at most `min_part_ms - 20`), it is cut there with why `silence` and the lead-in begins the next part (`lead_in_ms` is used only under `"share"`); otherwise the part goes on with the voice. A part that reaches `hard_max_ms` while not speech-like is cut there with why `silence`, without the look-back. Silence is therefore at most `hard_max_ms` a part, and a last part that is not speech-like ends with why `end` and is not voiced. A speech-like part is cut as REQ-CUT-002 says. |

## Setu, the recogniser router (shruti-setu)

| Id | Requirement | Tests |
|---|---|---|
| REQ-SETU-001 | The router asks the providers named for the clip's language, in order; a language not named takes the `*` order. | `the_first_provider_named_for_the_language_answers_and_any_other_language_takes_the_star` |
| REQ-SETU-002 | A provider's failure passes the clip to the next while the budget lasts; a refusal or an empty clip is not counted against the provider's health. | `a_failure_passes_the_clip_to_the_next_and_a_refusal_is_not_held_against_the_provider` |
| REQ-SETU-003 | `open_after` failures in a row open a provider's circuit for `cool_down_ms`; an open provider is not asked; an answer closes it. | `failures_in_a_row_open_the_circuit_and_an_open_provider_is_not_asked` |
| REQ-SETU-004 | With `hedge_after_ms`, a provider that has not answered by then is hedged: the next is asked as well and the first answer is taken. | `a_slow_first_provider_is_hedged_and_the_first_answer_wins` |
| REQ-SETU-005 | Each provider is given at most its `keyterms_max` key terms and at most what is left of the clip's budget; the router answers within the budget. | `key_terms_are_cut_to_each_provider_limit_and_the_budget_is_never_passed` |
| REQ-SETU-006 | A provider that names its languages is never asked another; settings naming an unknown provider, or two providers sharing a name, are refused. | `a_provider_that_does_not_hear_the_language_is_never_asked_and_bad_settings_are_refused` |
| REQ-SETU-007 | With a spend book (`SpendBook`, shared by every router of a hub), a metered provider is sent at most its seconds a day and a tenant at most its seconds a day on metered providers (UTC days of the wall clock); a provider over budget is passed over for the next (an unmetered one, such as an on-box recogniser, is never held back), and when the budget alone leaves nobody to ask the answer is `BudgetSpent`, which the hub keeps to ask again, never dropping the part. Seconds sent per provider are counted for statistics. | `a_spent_provider_is_passed_over_for_an_unmetered_one_and_nothing_left_is_budget_spent`, `a_tenant_day_is_held_on_metered_providers_only_and_days_begin_again` |
| REQ-SETU-010 | The ElevenLabs Speech to Text provider (`ScribeProvider`) reads the answer's `text` as the text and the `start`/`end` seconds of its items of type `word` as word times (spacing and sound events carry none); it gives no confidence. | `the_words_and_their_times_are_read_from_the_answer` |
| REQ-SETU-011 | It sends `POST /v1/speech-to-text` with the key in `xi-api-key`, `model_id` (`scribe_v3` unless set), `language_code` forced to the request's language (2 or 3 letters, region dropped), `timestamps_granularity=word`, `tag_audio_events=false`, the clip as a WAV `file`, and at most `keyterms_max` key terms (one `keyterms` field each; terms over 50 characters or 5 words, or with a character the service refuses, are left out); no idempotency header, as the service documents none. | `the_form_forces_the_language_cuts_the_key_terms_and_carries_the_key` |
| REQ-SETU-012 | A status of 401 or 403 is `Auth`, 429 is `Quota`, 5xx is `Unavailable`; 408 is `TimedOut`; any other 4xx is `Rejected` with its status. | `statuses_say_where_it_went_wrong` |
| REQ-SETU-013 | It answers within the request's budget plus the contract's slack: a slow service is `TimedOut`. | `a_slow_service_times_out_within_the_budget` |
| REQ-SETU-014 | An empty clip is refused with `EmptyClip` and nothing is sent. | `an_empty_clip_is_refused_without_a_request` |
| REQ-SETU-015 | An answer that is not JSON, or has no `text`, is `Broken`. | `an_answer_that_is_not_one_is_broken` |
| REQ-SETU-016 | It keeps the `Recognise` contract (shruti-hear's contract suite). | `the_provider_keeps_the_recogniser_contract` |
| REQ-SETU-017 | Its name (`scribe` unless set) and key-term limit are settable; no key, sound or word shows in its `Debug` form or its failures. | `the_name_and_limit_are_set_and_no_key_or_word_shows` |
| REQ-SETU-020 | The Deepgram provider reads the first alternative of the first channel: its transcript as the text, its confidence as a permille, the `start` and `end` of each word (seconds) as word times; an empty transcript is nothing heard. | `the_first_alternative_becomes_text_confidence_and_word_times` |
| REQ-SETU-021 | The Deepgram provider posts the clip as a WAV body (`Content-Type: audio/wav`) with `Authorization: Token <key>`, naming the model, the clip's language and smart formatting; it never asks Deepgram to detect the language. | `the_language_is_forced_and_the_key_and_sound_are_sent` |
| REQ-SETU-022 | The Deepgram provider sends the word list as `keyterm`, repeated and URL-encoded, cut to its `keyterms_max` (at most 100, and at most 1000 characters together); a model outside the `nova-3` family is sent none and says `keyterms_max` 0. | `key_terms_are_cut_to_the_limit_and_sent_only_to_models_that_take_them` |
| REQ-SETU-023 | Deepgram's statuses are named: 400, 415, 422 (and other refusals) are `Rejected`; 401 and 403 are `Auth`; 402 and 429 are `Quota`; 5xx are `Unavailable`. | `statuses_say_where_it_went_wrong` |
| REQ-SETU-024 | The Deepgram provider answers within the clip's budget plus the contract's slack: a server too slow is `TimedOut`. | `a_slow_server_times_out_within_the_budget` |
| REQ-SETU-025 | The Deepgram provider refuses an empty clip (`EmptyClip`) and a language code that is not a plain BCP-47 tag (`Refused`) before any request is sent. | `an_empty_clip_or_a_bad_language_is_refused_with_no_request` |
| REQ-SETU-026 | An answer that is not JSON, has no first alternative with a transcript, or is longer than the answer size cap is `Broken`. | `an_answer_that_is_not_one_is_broken` |
| REQ-SETU-027 | A Deepgram server out of reach is `Unavailable`; after any failure the next clip is heard normally. | `a_server_out_of_reach_is_unavailable_and_the_next_clip_is_heard` |
| REQ-SETU-028 | No key, listed word or heard text appears in the Deepgram provider's `Debug` form or its failures; its name is `deepgram` unless set otherwise. | `no_key_word_or_text_is_shown_and_the_name_can_be_set` |
| REQ-SETU-029 | Deepgram settings that cannot be sent are refused when set: plain `http://` to another computer, an address with a query, an empty model or name, a time to connect of 0, an empty key. | `settings_that_cannot_be_sent_are_refused` |
| REQ-SETU-030 | A Soniox stream's first message configures it: the model, raw 16-bit PCM at the stream's rate, one channel, the language as its only and strict hint, and the key terms as `context.terms`; the key goes in the `Authorization` header, never in a message. | `the_configuration_forces_the_language_and_sends_the_terms_with_the_key_in_a_header` |
| REQ-SETU-031 | Sound pushed to a stream reaches the service; a poll gives final words once each and then the provisional tail, which replaces the tail before it; `LiveText` keeps the final words and the tail apart. | `sound_goes_as_binary_frames_and_provisional_words_come_before_final_ones` |
| REQ-SETU-032 | Finishing a stream ends the sound as the service asks and gives the last final words within the budget. | `finishing_ends_the_sound_and_gives_the_last_final_words_within_the_budget` |
| REQ-SETU-033 | Finishing a stream whose service never finishes answers `TimedOut` within the budget. | `finishing_a_service_that_never_finishes_times_out_within_the_budget` |
| REQ-SETU-034 | A push never waits on the network: against a stalled service each push returns within a few milliseconds, and the sound the stream could not queue is dropped from the live pass and counted. | `a_push_never_waits_on_a_stalled_service_and_the_sound_dropped_is_counted` |
| REQ-SETU-035 | The live feed, apart from the router, opens its stream again after a failure, waiting a back-off that doubles up to a ceiling; it clears the provisional tail of the lost stream and counts failures, streams opened and sound dropped. | `the_live_feed_opens_again_after_the_service_drops_it_and_clears_the_lost_tail` |
| REQ-SETU-036 | A Scribe Realtime session names the model, the forced language, the PCM format of the stream's rate and the commit strategy in its query, with at most 50 key terms of at most 20 characters; the key goes in the `xi-api-key` header, never in the query. | `the_query_forces_the_language_and_format_and_carries_the_key_terms_within_limits` |
| REQ-SETU-037 | Scribe Realtime sound goes as `input_audio_chunk` messages of base64 little-endian PCM with the sample rate; partial transcripts are provisional, committed ones final; finishing sends a commit and gives the last committed words. | `sound_goes_as_base64_chunks_and_the_final_commit_gives_the_last_committed_words` |
| REQ-SETU-038 | An error message of the service fails the stream, and the stream takes no more sound; a language or sample rate the service does not take is refused at opening. | `an_error_of_the_service_fails_the_stream_and_a_language_or_rate_it_lacks_is_refused` |
| REQ-SETU-039 | Plain `ws://` goes only to this computer; any other address that is not `wss://` is refused; no `Debug` form shows the key. | `plain_sockets_go_only_to_this_computer_and_the_key_is_never_shown` |
| REQ-SETU-040 | The OpenRouter provider in chat mode posts to `/chat/completions` with `Authorization: Bearer <key>`, the configured model, temperature 0, a fixed instruction naming the forced language (name and code) that asks for a verbatim transcript only, without commentary or translation, and the clip as an `input_audio` part of base64 WAV. | `a_chat_request_carries_the_model_the_forced_language_the_clip_and_the_key` |
| REQ-SETU-041 | Key terms go to a chat model as a "spelling hints" list, cut to the provider's `keyterms_max` (100 by default), which it also reports to the router. | `key_terms_go_as_spelling_hints_cut_to_the_limit` |
| REQ-SETU-042 | The text is `choices[0].message.content` with only surrounding whitespace and one pair of surrounding quotation marks taken off; no word is changed; no word times are given; no request key is sent, as OpenRouter documents no idempotency header. | `an_answer_loses_only_its_surrounding_quotes_and_gives_no_word_times` |
| REQ-SETU-043 | Statuses 400, 413 and 422 are `Rejected`; 401 and 403 are `Auth`; 402 and 429 are `Quota`; 5xx are `Unavailable`. | `error_statuses_say_where_it_went_wrong` |
| REQ-SETU-044 | A server slower than the budget is `TimedOut` within the budget and the contract's slack, and the next clip is heard normally. | `a_slow_server_is_timed_out_within_the_budget` |
| REQ-SETU-045 | An empty clip is refused as `EmptyClip`, and a malformed language code as `Refused`, without a request. | `an_empty_clip_is_refused_without_a_request` |
| REQ-SETU-046 | An answer that is not JSON, has no choice, or has empty content is `Broken`; an `error` object in a `200` answer is the failure its code stands for. | `garbage_an_empty_content_and_an_error_body_are_failures` |
| REQ-SETU-047 | In transcription mode the provider posts to `/audio/transcriptions` with the model, the primary language code, temperature 0, `response_format: json`, the clip as base64 WAV `input_audio` and the key terms as `keyterms` cut to the limit; an empty `text` is nothing said. | `a_transcription_request_names_the_language_code_and_sends_key_terms` |
| REQ-SETU-048 | `HTTP-Referer` and `X-Title` are sent only when set; the provider's name is settable; no key or word appears in its `Debug` form. | `application_headers_are_sent_only_when_set_and_nothing_secret_is_shown` |
| REQ-SETU-049 | Two OpenRouter providers with different names and models serve one router, the second answering when the first fails. | `two_instances_with_different_models_serve_one_router` |

## Tula, the scorer (shruti-tula)

| Id | Requirement | Tests |
|---|---|---|
| REQ-TULA-001 | Both texts are normalised the same way before scoring: lowercase (each character alone), punctuation stripped (apostrophes removed, every other Latin mark and the danda `।` and double danda `॥` made a space), whitespace folded, Bengali digits mapped to ASCII or ASCII to Bengali when asked; zero-width characters are always dropped and the Bengali letters with two canonical spellings always take NFC's. | `the_normaliser_folds_case_punctuation_whitespace_digits_and_bengali_spellings` |
| REQ-TULA-002 | The word error rate is the substitutions, deletions and insertions of a Levenshtein alignment over words, over the reference's words, as a ratio of whole numbers rounded once, half up, to thousandths. Two empty texts score 0; an empty reference with words heard has no rate (none in thousandths, infinite as a float); an empty hypothesis scores 1000. | `known_word_error_rates_and_the_empty_texts` |
| REQ-TULA-003 | The alignment is always the same: on a tie a cell prefers the diagonal, then a deletion, then an insertion, and the counts alone (kept in memory proportional to the shorter text) equal the alignment's. | `ties_prefer_the_diagonal_and_the_alignment_never_changes` |
| REQ-TULA-004 | Bengali text scores with the danda and double danda ignored, Bengali and ASCII digits equal when mapped, and each vowel sign or other combining mark one character of the character error rate. | `bengali_text_with_danda_and_bengali_digits` |
| REQ-TULA-005 | Mixed Bengali and English text scores word by word, case folded in the Latin words; the character error rate counts the characters of the normalised texts, spaces included. | `mixed_script_and_the_character_error_rate` |
| REQ-TULA-006 | Key terms are counted apart: each term a word sequence after normalisation, its occurrences in the reference expected, the smaller of the two counts found, the terms heard fewer times missed, the extra occurrences false alarms; empty and repeated terms are skipped. | `key_terms_are_word_sequences_counted_apart` |
| REQ-TULA-007 | A text of more than 20,000 words (or characters, for the character error rate) is refused with an error instead of a huge table; a pair too long to align within 16 MiB of choices is refused by the aligning scorer and counted by the counting one. | `texts_past_the_limits_are_refused` |
| REQ-TULA-008 | A corpus sums every utterance's counts (a micro-average of word and character error rates and of key terms missed) and keeps the utterances of highest word error rate, worst first, ties to the one with more errors, then the one added first. | `a_corpus_sums_every_word_and_keeps_the_worst` |
| REQ-TULA-009 | The expected normalised texts, counts, rates, alignments and key-term counts of a set of cases are kept in `crates/shruti-tula/tests/vectors.json`, written from the crate, so the JavaScript port (`npm/shruti-tula`) is checked against the same numbers. | `the_vectors_file_matches` |
| REQ-TULA-010 | With numbers as digits (`Normaliser::numbers(Numbers::Digits)`, off by default; `numbers: "digits"` and `--numbers digits` in the JavaScript port), English number words become canonical ASCII digits on both sides: zero to nineteen, the tens with a unit spaced or hyphenated, `hundred`, `thousand`, `lakh`, `million`, `crore`, `billion`, `and` only inside a number, `a` only before `hundred` or a scale word, decimals with `point`; scale words descend and each group fits below the one before; words that do not continue a number start a new one; a number before an English ordinal (not `second`) is left as words. | `english_number_words_become_canonical_digits` |
| REQ-TULA-011 | With numbers as digits, Bengali number words become canonical ASCII digits: a word for each of 0 to 99 with its common variant spellings, hundreds as `শ`, `শো` or `শত` spaced or joined to the count, `হাজার`, `লাখ`/`লক্ষ`, `কোটি`, `সাড়ে` as a half added to the count after it, `দেড়` (1.5), `আড়াই` (2.5), decimals with `দশমিক`; words with a classifier and ordinals are left as written. | `bengali_number_words_become_canonical_digits` |
| REQ-TULA-012 | With numbers as digits, Bengali digits become ASCII whatever the digits setting, and digit literals are made canonical: group commas dropped (`1,500`, `15,00,000`), no leading zeros but `0.5`, no trailing zeros after the point, a run that is not one number left to the other steps; words around a number (units) are kept; no floating point; a value past 10^20, more than 12 digits after the point, or a literal of more than 24 characters is left as written, and an expression takes at most 32 words. With numbers kept the normaliser is unchanged. | `digit_literals_units_mixed_scripts_and_the_bounds` |
| REQ-TULA-013 | A reference in number words and a hypothesis in digits (or the reverse) that mean the same score a word error rate of 0 with numbers as digits, and above 0 without; key terms are compared in the same form. | `numbers_in_words_and_digits_score_alike_only_when_asked` |

## Maya, the fault simulator (npm/shruti-maya)
| Id | Requirement |
|---|---|
| REQ-MAYA-001 | `node npm/shruti-maya/bin/maya.js [--scenario <ids>] [--seed <n>] [--hub fake\|real\|both] [--profile fast\|full] [--json]` runs the scenarios of `docs/maya-scenarios.md` and prints one result per scenario and hub (`ok`, `red`, `emulated`, `skipped(<reason>)`); it exits 1 when any result is red and 2 for a bad argument or an unknown scenario; `--matrix` lists every row of the fault matrix with what covers it. |
| REQ-MAYA-002 | Every number a scenario draws comes from its seed (xoshiro128** seeded by splitmix64), each purpose from its own stream keyed by the seed and a label, so the same seed draws the same sound, faults and scripted answers, and drawing more for one purpose moves no other; a red result prints `seed=<n> scenario=<id>`. |
| REQ-MAYA-003 | The fault proxy between the client and the real hub cuts every connection and refuses new ones until restored, stalls the bytes both ways with the connections kept open, delays every chunk in order, and resets open connections. |
| REQ-MAYA-004 | The emulated browser runs npm/shruti-browser's own page and worker modules, one instance per tab and worker; its Web Locks are exclusive with `ifAvailable` and `steal`, and a crashed tab's locks go at once to the next waiting; its IndexedDB outlives tabs, workers and a browser restart; without SharedWorker each tab gets a dedicated worker shaped as the browser's (no `close()`). |
| REQ-MAYA-005 | The common checks: sample accounting (captured, taken, heard; red on any lost or extra sample, a `missing` part or a part shorter than its cut), duplicates by part and by `soundSha256` across re-homes, orphan rows, truthful state, unhandled errors and the 200 ms stop; a check that cannot be made is `skipped` with its reason, never ok. |
| REQ-MAYA-006 | The fake hub speaks the WebSocket protocol to the repository's client: one speaker per dictation unless `takeOver` (the first `replaced`), non-speakers' sound `notAllowed`, parts committed once and in order with `soundSha256` of their samples, a part that never came reported `missing`, sound after a hole refused with where it expects, expiry without a session (`gone`), and a kill and restart that keep the journal, lose the sound and send the speaker `sendAgainFrom`. |
| REQ-MAYA-007 | The real hub is `shruti-server` (from `SHRUTI_SERVER`) with a config Maya writes: its journal in files, hearing through Maya's scripted recogniser over HTTP; killed with SIGKILL and started again, it rebuilds its dictations from that journal; a hub that ends by itself is a red result. |
| REQ-MAYA-008 | CI builds `shruti-server` and runs `maya.js --hub both --profile fast`; in the release workflow every publishing job needs that run, so a red result blocks a release. |
| REQ-MAYA-009 | Scenario S16, drain and restart: the hub drains (on the real hub `POST /v1/admin/drain` or `SIGTERM`, by the seed; on the fake hub its model of a drain: `goAway`, `draining` refusals, hearings under way finished, sound lost), ends with 0 and starts again on its journal; P13, from the drain's start to the first sound the restarted hub takes, is at most 5 s, with zero loss and no duplicates; an exit after a drain is never counted as a crash. |
| REQ-MAYA-010 | The fake hub gives speakers leases and leads a handover as the real hub: `handingOver` to a speaker that said `handsOver`, the new speaker welcomed once it left or after 1.5 s, then its open part, the parts after it and the sound it may still have held for the hub's resume time; the replaced speaker back with its lease sends only those, the held parts it did not send are discarded when it leaves, and those that never came are missing when the hold ends. Scenario MD-offline: the first device goes off the network and its speaking tab dies as a second device takes over; 30 s later it is back and what it kept is heard under its own numbers, zero loss, nothing missing, no overlap. |
| REQ-MAYA-011 | The fake hub journals a hold as the real hub: a kill keeps it (not the speaker that came back, nor the sound) and a restart holds it again until the same moment. Scenario MD-crash: as MD-offline, and the hub is killed 1 to 3 s after the second device was welcomed and started again on its journal 2 to 4 s later; the second device resumes, nothing is missing while the first is away, and 30 s after the takeover the first device's kept parts are heard under their own numbers, zero loss, nothing missing, no overlap. |
| REQ-MAYA-012 | Scenario S8 freezes a speaker tab with its Web Locks held (nothing of the page runs, its capture gives no frames) and is red unless the viewer shows `speakerGone` within 0.5 s, as after a crash that frees them. |

## Nighantu, the term matcher (shruti-nighantu)

| Id | Requirement | Tests |
|---|---|---|
| REQ-NIGHANTU-001 | A text is split into words at whitespace and punctuation (the danda included); every proposal's span is the first character and the one after the last (Unicode scalar values) of its words in the text as given, and its heard text is that part of the text unchanged: Nighantu proposes and never rewrites. | `spans_point_into_the_text_as_given_and_the_text_is_never_changed` |
| REQ-NIGHANTU-002 | Words equal to a term's spelling as written (zero-width characters and the two spellings of a Bengali letter aside) match exactly at 1000 permille; equal once folded (case, Latin diacritics, apostrophes, Bengali digits, spacing) they match at 950. | `exact_and_folded_matches` |
| REQ-NIGHANTU-003 | Folded forms a few edits apart match by edit distance (substitution, insertion, deletion, adjacent transposition) over units (a letter with its Bengali signs): no edits below 4 units, 1 for 4 to 6, 2 from 7; the score is 900 less the thousandths of the term edited. | `edit_matches_within_a_threshold_by_length` |
| REQ-NIGHANTU-004 | Spans in the same script with the term's sound key (a documented consonant skeleton written by the crate) match phonetically at 450 plus 50 for each letter of the key, up to 6; keys shorter than 2 letters and terms shorter than 3 units are not compared by sound; on equal scores an edit match ranks first. | `phonetic_matches_by_the_sound_key` |
| REQ-NIGHANTU-005 | Bengali letters are transliterated by a fixed table to a Latin spelling, so a span in one script matches a term in the other by the same sound key; the score is 900 less the thousandths of the Latin spelling edited when within the threshold, else the phonetic score. | `bengali_and_latin_match_through_the_transliteration` |
| REQ-NIGHANTU-006 | A term of several words matches a run of words in order; a term of `k` words is compared with runs of `k - 1` to `k + 1` words, joined, so a term heard as one word or a word heard as two is found. | `multi_word_terms_match_over_word_sequences` |
| REQ-NIGHANTU-007 | Per span the candidates are ranked by score, kind, term id and spelling; spans that overlap are settled by the best candidate's score, then the longer span, then the earlier; at most `max_proposals` spans, each with at most `max_others` other candidates, in the order of the text; candidates below `min_score_permille` and layers turned off are left out. | `overlaps_are_settled_by_score_then_length_then_place` |
| REQ-NIGHANTU-008 | A lexicon of more than 50,000 terms, a term with an empty or repeated id, more than 16 aliases, an id or spelling of more than 100 characters, a spelling of no words or more than 6, and a text of more than 10,000 words are refused with a typed error. | `lists_and_texts_past_the_limits_are_refused` |
| REQ-NIGHANTU-009 | The same lexicon and text always give the same proposals, whatever the order the terms were given in. | `the_order_of_the_terms_changes_nothing` |
| REQ-NIGHANTU-010 | The work of a find is bounded and counted: windows of at most the term lengths plus one, the edit layer only over spellings within 2 units of a window's length and turned away by a 64-bit test before most distances, each distance banded to its threshold. | `ten_thousand_terms_and_two_hundred_words_take_bounded_work` |
| REQ-NIGHANTU-011 | The expected proposals (with what is attached to them), transliterations and sound keys of a set of lexicons and texts are kept in `crates/shruti-nighantu/tests/vectors.json`, written from the crate, so the JavaScript port (`npm/shruti-nighantu`) is checked against the same results. | `the_vectors_file_matches` |
| REQ-NIGHANTU-012 | Numbers (ASCII or Bengali digits, one decimal part), patterns of counts (`1+0+1`) and units right after a number are read as fixed words: never matched loosely (a window and a spelling are compared by edits or sound only when their fixed words are the same, `2 5` is not `25`), and the fixed words right after a proposal (or, when none, right before it) come with it as written, a run between two proposals going with the first. | `numbers_units_and_patterns_are_attached_as_written`, `numbers_are_never_matched_loosely` |
| REQ-NIGHANTU-013 | Units come from a documented table of Latin and Bengali abbreviations, matched in any case; a host adds up to 64 more of at most 16 characters each, and an empty unit, one with whitespace or a digit first, or too many, are refused with a typed error. | `a_host_adds_units_within_limits` |
| REQ-NIGHANTU-014 | Among the candidates for a span, a term's prior ranks after the score and before the kind; with a prior band set, the candidates within that band of the best score rank by prior first; the order of overlapping spans is by their highest score, whatever the priors. | `priors_rank_candidates_of_equal_or_near_scores` |

# Requirements of Sankshep at the hub (shruti-serve, shruti-hear, shruti-setu, shruti-sankshep-sidecar)

## Sankshep at the hub
Sankshep is the optional compressed sound path; it uses the Opus codec, is off by default and is gated (`docs/sankshep.md`).

| Id | Requirement |
|---|---|
| REQ-SANKSHEP-001 | The hub takes Sankshep parts only when its config says `[sankshep] enabled = true`, which needs a `decoder`; off is the default. `timeout_ms` (100 to 60000), `restarts_max` (1 to 100) and `store_bytes_max` (above 0) are checked and named when out of range; an unknown key is refused. |
| REQ-SANKSHEP-002 | A Sankshep sound is a `sound` command with `codec: "opus"`, `offset: 0` (a whole part), `samples` (1 to 480000), `preSkip` (0 to 1280) and 1 to 1600 base64 `packets` of 1 to 1275 bytes each; anything else is refused by name (`message.command.codec`, `.offset`, `.samples`, `.preSkip`, `.packets[i]`). A sound command without `codec` is read as before. JSON transports (WebSocket, HTTP) only. |
| REQ-SANKSHEP-003 | With Sankshep off, no welcome says `sankshep` and a Sankshep sound does not fit (`problem` at `message.command.codec`); with it on, every welcome says `sankshep: true`. |
| REQ-SANKSHEP-004 | With Sankshep on, a speaker's Sankshep sound is decoded in the sidecar before the session's next message is read, and its decoded samples go to the engine as an ordinary `sound` at offset 0 (answered by the engine: `taken`, `alreadyHad`, ...); the part is heard like any other and its phrase carries `soundSha256` over the decoded samples. A part the decoder cannot decode (unavailable, a bad packet, fewer samples than `samples`) is answered `refused` with `why: { kind: "conflict", rule: "sankshep not decoded" }` and changes nothing. A sender that is not the speaker is not allowed. |
| REQ-SANKSHEP-005 | The packets of decoded Sankshep parts are kept beside their dictation and part, bounded by `store_bytes_max`; the oldest part goes first, a part larger than the bound is not kept, and a part that went is heard and forwarded from its decoded samples. |
| REQ-SANKSHEP-006 | A heard Sankshep part whose decoded samples are the clip heard is forwarded (`forward_sound`) as its Ogg file made from the packets as sent, never encoded again (`Content-Type: audio/ogg; codecs=opus`), with `Shruti-Compressed-Sha256` (its `compressedSha256`) and `Shruti-Sound-Sha256` (the decoded samples' digest), once per part; its phrase carries both digests. Any other part is forwarded as WAV as before. |
| REQ-SANKSHEP-007 | A recogniser's request carries the part's Ogg file beside its decoded samples (`Request::compressed`) only when the clip heard is that Sankshep part's decoded samples; a recogniser takes it only in a format of its `accepts` list, and `Debug` shows its length only. |
| REQ-SANKSHEP-008 | The Scribe batch and Deepgram pre-recorded providers send a Sankshep part's Ogg file as it is (`clip.ogg`, `audio/ogg`) when their `accepts` lists `ogg-opus`, and WAV otherwise; every other provider sends PCM. |
| REQ-SANKSHEP-009 | A recogniser's `accepts` defaults to the formats its endpoint's documentation lists (`docs/sankshep-providers.md`): `["pcm16", "ogg-opus"]` for `scribe` and `deepgram`, PCM only for every other kind. A list without `pcm16`, an unknown id, or `ogg-opus` for an endpoint whose documentation does not list it, is refused. |
| REQ-SANKSHEP-010 | The decoder sidecar's protocol (length-prefixed bodies on stdin and stdout; ready, request, reply) reads back as written, and a request out of bounds is neither sent nor taken. |
| REQ-SANKSHEP-011 | A part's Ogg file holds the packets unchanged in pages with valid checksums, an identification header with the pre-skip (at 48 kHz) and a last granule position that trims the end to the part's samples; `compressedSha256` is the SHA-256 of each packet's length (u16, little-endian) and bytes, in order. |
| REQ-SANKSHEP-012 | The fake codec (`SKF0` and the samples of up to 20 ms per packet) that every Sankshep test shares carries samples exactly and refuses packets that are not its own or too short. |
| REQ-SANKSHEP-013 | The sidecar is supervised: a part is decoded sample for sample, a refusal keeps the sidecar, and a crash, a hang (past `timeout_ms`), garbage or an answer to another part fails that part in time and the next part goes to a new sidecar. |
| REQ-SANKSHEP-014 | Sidecar starts are bounded within a minute (a crashing sidecar then rests, unavailable), with a growing pause after each failure; a missing program, one that never says ready, or one that names another decoder than `pinned` is unavailable; a part out of bounds is refused before anything starts or is sent. |
| REQ-SANKSHEP-015 | Built with the `libopus` feature, the sidecar names the pinned libopus (`libopus 1.6.1`) and decodes a part encoded by libopus (20 ms packets, mono, 16 kHz, 24 kbit/s, the pre-skip given) to exactly the part's samples, aligned and close to the original. |

# Requirements of recognisers' failure reasons (shruti-hear, shruti-setu, shruti-serve)

## Why a recogniser failed

A key refused, a quota used up, a failed TLS handshake and a server out of reach are told apart, so a host can tell
a bad or expired key from an outage (`docs/server.md`, "Why a recogniser fails").

| Id | Requirement |
|---|---|
| REQ-FAIL-001 | One reading of HTTP statuses for every recogniser (`HearFailure::of_http_status`): 401 and 403 are `Auth` with the status; 402 and 429 are `Quota` with the status and the `Retry-After`; 408 is `TimedOut`; any other 4xx is `Rejected` with the status; 5xx is `Unavailable`; anything else is `Broken`. `Auth`, `Quota` and `Rejected` reach the core as `refused`, `Tls` as `unavailable`. |
| REQ-FAIL-002 | A `Retry-After` is read as seconds or as an HTTP date against the wall clock, at most a day; anything else is no wait. |
| REQ-FAIL-003 | Every maker that speaks HTTP or a socket (the HTTP and JSON recognisers, Scribe, Deepgram, OpenRouter in both modes, Scribe Realtime and Soniox) names a 401, 403, 402, 429 (with its `Retry-After`), 400 and 500 as REQ-FAIL-001 says, a connection refused as `Unavailable`, and a TLS handshake that fails as `Tls`; a streaming service's own word for a refused key or a used-up quota is `Auth` or `Quota`. |
| REQ-FAIL-004 | The router sets a member that refused its key aside at once for `auth_cool_down_ms` (ten minutes by default), and one whose quota is used up for its `Retry-After` (at most an hour) or the cool-down, marking it (`Health::aside_for`) and in the shared spend book for every other router; the clip goes to the next member; a rejected request does not set a member aside; with nobody left to ask, the clip is answered with the reason. |
| REQ-FAIL-005 | A recogniser's failure is counted in `shruti_recogniser_failures_total{recogniser,why,status}` (a router's members under their own names), in `shruti_hearings_total` as the outcome `refused` for a key, quota or request refused, and the engine's `hearingFailed` fault that follows is counted under the reason (`why="auth"`, `quota`, `tls`, `rejected`) rather than the engine's own. |
| REQ-FAIL-006 | A failing recogniser is logged on one line per recogniser and reason (`recogniser-failing recogniser=… why=… status=… count=…`): the first at once, then at most one a minute with the count since the last; the line holds no key, header, address, sound or text. |
| REQ-FAIL-007 | A recogniser failing on its key raises a Nadi alert with each of its log lines, carrying the recogniser, `why: "auth"`, the status and the count, counted in `shruti_alerts_total{budget="recogniserAuth"}` and given to the committer's pull. |

# Requirements of speaker turns (shruti-hear, shruti-setu, shruti-server, shruti-serve, shruti-tula, npm)

## Speakers
Who spoke each part's words, with Kantha (`docs/protocol.md`, "Speakers"): off unless the hub's config has `[kantha]`,
behind the cargo feature `kantha`; the engine never sees speakers.

| Id | Requirement |
|---|---|
| REQ-SPEAKERS-001 | A recogniser's speaker turns are runs of words (`fromWord`, `toWord`, its own `label`, an optional confidence, the lowest of its words'): words in a row with the same label make one turn; a label that is not 1 to 64 ASCII letters, digits, `-`, `_`, `.` or `:` makes none; turns pass with a heard text only when each lies inside its words, in order, none overlapping, else none pass. `Recognise::hear_diarized` gives them; its default gives none. |
| REQ-SPEAKERS-002 | Scribe (batch) is asked to tell speakers apart (`diarize=true`) only when its recogniser says `diarize = true`, off by default; then each word's `speaker_id` becomes its turns. |
| REQ-SPEAKERS-003 | Deepgram is asked to tell speakers apart only when its recogniser says `diarize = true`, with `diarize_model` (`latest` unless the config names another; its deprecated `diarize=true` is never sent); then each word's `speaker` (a number) and `speaker_confidence` become its turns. `diarize_model` alone, or on another kind, is refused; `openrouter` takes no `diarize`. |
| REQ-SPEAKERS-004 | Setu's router passes the turns of the member that answered through, and so does a named member. |
| REQ-SPEAKERS-005 | An `http-json` recogniser reads a word's speaker label (a string or a whole number) at `answer.word_speaker`, only when set, and only from words that are the text's words; a bad path is refused. |
| REQ-SPEAKERS-006 | The hub sends a part's speakers (`{ kind: "speakers", speakers: { part, speaker, turns: [{ fromWord, toWord, speaker, confidence }], people: [{ speaker, role, enrolled }] } }`) to every session of the dictation, not numbered and not journalled; it keeps the last of each part (at most 4096 parts) and sends them again to a session that attaches, after its events; a dictation that is gone or ended takes none, and one busy hearing is not waited for (`Delivered::Busy`). gRPC leaves the message out. |
| REQ-SPEAKERS-007 | With `[kantha]` (checked: `budget_ms` 100 to 30000, `queue_max` 1 to 64, `join_gap_ms` up to 10000, `arguments` only with `command`; refused by a hub built without the feature; a recogniser's `diarize` or `answer.word_speaker` needs it), each committed phrase's part is resolved by its dictation's Kantha resolver from the host's label on its cut (the role), the recogniser's turns (word ranges turned into samples by the phrase's word times, scoped to the part) and the sidecar's turns (scoped to the dictation): a label wins over the recogniser's labels and names its speaker for later parts, speaker numbers never change, and a part nothing speaks for has no speakers. |
| REQ-SPEAKERS-008 | A part's phrase is never held for its speakers: the hub's watcher only queues the phrase (a full queue drops its speakers), a part's sound goes to the sidecar's bounded queue or nowhere, and a sidecar that is missing, busy or failing gives no turns at once, so speakers follow their phrase soon, whatever the sidecar's budget. |
| REQ-SPEAKERS-009 | Tula's diarization error rate (cargo feature `kantha`) is kantha-core's: on the shared RTTM files and vectors (`crates/shruti-tula/tests/der`) it gives the expected scored, missed, false-alarm and confusion samples, rate and mapping, the corpus sums, and the RTTM errors by line and problem. |
| REQ-SPEAKERS-010 | Tula's JavaScript port (`npm/shruti-tula`: `parseRttm`, `der`, `derPermille`, `derPlus`) gives exactly the same numbers, mapping and errors on the same vectors. |
| REQ-SPEAKERS-011 | The client keeps the last speakers of each part (`Session.speakers`) and gives every `speakers` message to `onMessage`; the browser package gives each to the page (`onSpeakers`), keeps the last of each part (`speakers()`), and hands those the worker kept to a tab that attaches. |
| REQ-SPEAKERS-012 | Maya's scenario S21 (the scripted recogniser saying who spoke each word, labels on some parts, the real hub's sidecar failing at once with a 30 s budget) is red unless every phrase has its speakers after it, a label is one speaker everywhere and the recogniser's labels new speakers, numbers never change, a viewer attaching later gets the last speakers of every part, and no phrase or speakers message waits: on both hubs. |
