# Security Policy

## Supported versions

| Version | Supported |
| ------- | --------- |
| 0.1.x   | :white_check_mark: pre-release; fixes go into the next 0.1.x |

Shruti is not yet 1.0. Until then the public API may change between minor versions.

## Reporting a vulnerability

Please report security issues privately through
[GitHub Security Advisories](https://github.com/fahara02/symlab-shruti/security/advisories/new) rather than opening a
public issue.

Include:

- the affected version, operating system and Rust version,
- a minimal reproduction: the settings and the sequence of commands, moments and answers, or a simulator seed,
- the expected and observed behaviour, and
- the possible impact, such as a panic, a dictation that never ends, memory past its limit, or heard text or sound
  showing up where it should not.

Do not send real recordings or real dictated text. Marked test words show a leak just as well.

Reports are acknowledged as soon as possible and coordinated disclosure is preferred. Security fixes are noted in the
changelog without exploit details before a fix is available.

## Private data

Dictated sound and text are private. Guarantee 12 of `DESIGN.md`, "Leaves nothing behind", covers the library:

- **No sound or text in `Debug` or errors.** The `Debug` form of heard text (`Spoken`), sound (`Clip`) and frames
  (`Frame`) shows lengths only. Heard words never appear in the `Debug` form of steps, answers, refusals, failures,
  internal faults or settings problems. The guarantee file `leaves_nothing_behind` searches every such text for marked
  words.
- **No sound is kept.** A part's sound is released once it has been heard. A finished dictation holds no sound. Sound is
  never in an event, so never in a journal.
- **The text journal is the host's.** Events hold the heard words, because they are the dictation. `shruti-core` keeps
  them in memory only, inside the `Dictation`. Where a host writes them to disk, how long it keeps them and who may read
  them is the host's decision and responsibility. The later server will delete its journal when a dictation ends or
  expires, and can keep it in memory only.
- `shruti-core` has no clock, no input or output, no network and no `unsafe` code, and depends on nothing outside `std`.

## Limits, stated openly

- No engine can promise that recognition is right. Shruti makes known doubt visible; it cannot find a mistake on which
  every recogniser agrees with confidence.
- Guarantee 12 covers the engine. What a cloud recogniser keeps is decided by that provider and the host's contract with
  it.
- After a crash, a cloud request that left before its answer was written down may be made and billed again. The text
  still counts once.
- Releasing memory is not proof that no trace of it remains in the computer's memory.
