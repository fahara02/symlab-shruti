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

## 9 The user's text is the user's
| Id | Requirement |
|---|---|
| REQ-USER-001 | An item the person edited is never changed, moved or removed by the engine. |
| REQ-USER-002 | A placement prepared before the person's last edit, undo or answer is refused as stale, and a new one is asked for. |
| REQ-USER-003 | An undo leaves the person's items built from that phrase alone and names them in its event. |
| REQ-USER-004 | Text the person typed in answer to a question is theirs and is never placed by the engine. |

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
| REQ-DOUBT-006 | Decisive words and word lists belong to a language; a hearing wish carries its own language's list only. |

## 11 Bounded
| Id | Requirement |
|---|---|
| REQ-BOUND-001 | Sound held by one dictation never passes its limit, whatever the rate and block length; a frame over it is refused and changes nothing. |
| REQ-BOUND-002 | Open parts, parts, part length, gaps, events, items, spans and questions each have a limit, and reaching one is a typed answer. New parts and the person's commands stop at the events limit less a reserve that lets work already begun finish, so the events of a dictation never pass their limit; each rebuild adds at most two. |
| REQ-BOUND-003 | Every wish has a moment after which it is no longer awaited. |
| REQ-BOUND-004 | After start, a sound frame allocates no memory in the core. |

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

## Fixed when it compiles
| Id | Requirement |
|---|---|
| REQ-TYPE-001 | A dictation can only be started from checked settings; checked settings can only be made by the check. |
| REQ-TYPE-002 | Sample offsets, sample counts, moments, durations, part numbers, event numbers and revisions are types of their own and do not mix. |
| REQ-TYPE-003 | A proposed placement has no field for text. |

## Traced to the sound
| Id | Requirement |
|---|---|
| REQ-TRACE-001 | When a recogniser gives word times, the core checks them (one per word, never running backwards, inside the part) and keeps them; any placed words can be traced to the stretch of sound they were said in. Times that do not fit refuse the answer, and the next recogniser is asked. |

## Spoken commands
| Id | Requirement |
|---|---|
| REQ-VOICE-001 | A phrase that is, as a whole, one of the language's command phrases is a command: "scratch that" takes out the phrase before it and itself, as an event, leaving the person's items theirs. The same words inside a longer phrase are just words. |

## Live words
| Id | Requirement |
|---|---|
| REQ-LIVE-001 | A word of live text stands still once two readings in a row agree on it, except the last word of a reading and a number at the end, which may still grow; repeated words are kept. |
| REQ-LIVE-002 | Live words are read for open parts only, one reading at a time, after the set amount of new sound. |

## Simulation
| Id | Requirement |
|---|---|
| REQ-SIM-001 | Seeded whole dictations with every fault of the world keep all checks at every step; a failing seed is printed and runs again alone. |

# Requirements of shruti-place

| Id | Requirement |
|---|---|
| REQ-PLACE-001 | The rule placer sends a sentence that is nothing but a field's heading to "not placed" and the words after it to that field; otherwise a sentence goes to the field whose terms it holds most (a tie to the first on the page), else to the cursor's field to confirm, else "not placed". |
| REQ-PLACE-002 | A model's value becomes spans of heard words, found whole and in spoken order; a value not heard is dropped and counted, never written; words no value took are shown as not placed. |
| REQ-PLACE-003 | A description of fields is checked against the layout: unknown fields, groups, doubled fields and over-long headings are reported at once. |
| REQ-PLACE-004 | The core takes every proposal of the rule placer: no refusal and no word left out. |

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

# Requirements of shruti-hear

## The HTTP recogniser (feature `http`)
| Id | Requirement |
|---|---|
| REQ-HTTP-001 | The HTTP recogniser sends `POST {address}/v1/audio/transcriptions` with the clip as a 16-bit mono WAV at the clip's rate, the model, the language always named (its code without region), the word list as a prompt of whole words within a character cap, `response_format=verbose_json` and, when asked, `timestamp_granularities[]=word`; a server that refuses `verbose_json` is asked again for `json` within the same budget, and for `json` from then on. |
| REQ-HTTP-002 | The request's budget is a hard deadline: connecting, sending and reading end by it, and a server too slow is answered `TimedOut` within the budget and the contract's slack. |
| REQ-HTTP-003 | An empty clip is refused before anything is sent. A refusal of the request (4xx) is `Refused`; a server out of reach (connection refused, 5xx, a key or address not taken, 429) is `Unavailable`; an answer that is not JSON, has no text or passes the bounded read is `Broken`. |
| REQ-HTTP-004 | Word times the server gives in seconds become `WordTime` in milliseconds; the driver passes them on only when they fit the text (one per word, in order, inside the clip), and otherwise answers the text alone. |
| REQ-HTTP-005 | With a dictation id set by the host, each hearing sends `Idempotency-Key: <dictation id>-<request key>` from the wish's `request_key`; without one, no such header. |
| REQ-HTTP-006 | No key, sound, word or heard text appears in the `Debug` form or the errors of the recogniser and its settings; keys are a type whose `Debug` is redacted; the library reads no key from the environment; plain `http://` goes to this computer only, unless the host allows it. |
| REQ-HTTP-007 | The HTTP recogniser keeps the recogniser contract (`contract::check`) against a fake server. |
