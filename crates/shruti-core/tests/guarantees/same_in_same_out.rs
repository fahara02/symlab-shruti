//! Guarantee 13, Same in, same out: the same commands, moments and recogniser results always
//! give the same events. This file runs seeded worlds and seeded clients twice and compares
//! every step and every byte, checks the encoding's version and its canonical form, rebuilds the
//! durable state from the events after every step, and holds a table of fixed digests for fixed
//! seeds that must come out the same on Linux and on Windows (`cargo xtask same`).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    missing_docs,
    unused_results
)]
#![allow(clippy::too_many_lines, clippy::cognitive_complexity)]
#![allow(
    clippy::wildcard_enum_match_arm,
    clippy::too_many_arguments,
    clippy::type_complexity
)]

#[path = "../support/mod.rs"]
mod support;

use shruti_core::*;
use support::rng::Rng;
use support::setup::*;
use support::world::World;

/// One second of sound at 16 kHz.
const SECOND: usize = 16_000;

const WORDS: [&str; 10] = [
    "the", "left", "right", "no", "water", "small", "12", "dust", "not", "seen",
];

/// A seeded client: parts with frames in a random order, two hearings that may differ, the
/// placer placing everything, a person who edits, answers and undoes, then stop. Returns the
/// dictation and every step, the start included.
fn client_run(seed: u64) -> (Dictation, Vec<Step>) {
    let mut rng = Rng::new(seed);
    let second = rng.chance(500);
    let (mut dictation, start) = start_with(|draft| {
        draft.live_words = false;
        draft.second_hearing = second;
    });
    let mut steps = vec![start];
    let mut now = 0;
    let parts = rng.between(1, 4) as u32;
    let mut send = |dictation: &mut Dictation, now: u64, command: &Command| {
        let step = dictation.step(TimeMs(now), command);
        steps.push(step.clone());
        step
    };
    for part in 0..parts {
        let begin = u64::from(part) * 20_000;
        let mut all = frames(part, begin, SECOND);
        for index in (1..all.len()).rev() {
            all.swap(index, rng.below(index as u64 + 1) as usize);
        }
        let mut wishes = Vec::new();
        for frame in all {
            now += rng.below(40);
            wishes.extend(hear_wishes(&[send(
                &mut dictation,
                now,
                &Command::Sound(frame),
            )]));
        }
        let cut = Command::Cut {
            part: PartNo(part),
            part_start: SampleOffset(begin),
            length: Samples(SECOND as u64),
            voiced: true,
        };
        wishes.extend(hear_wishes(&[send(&mut dictation, now, &cut)]));
        let words: Vec<&str> = (0..rng.between(1, 5)).map(|_| *rng.pick(&WORDS)).collect();
        for (index, wish) in wishes.iter().enumerate() {
            let mut text = words.clone();
            if index > 0 && rng.chance(500) {
                text.push(*rng.pick(&WORDS));
            }
            let answer = WishAnswer::Heard {
                text: Spoken::new(text.join(" ")),
                confidence: Permille::new(rng.below(1001) as u16),
                provisional: false,
            };
            now += rng.below(500);
            let step = send(
                &mut dictation,
                now,
                &Command::Result {
                    wish: wish.id,
                    answer,
                },
            );
            for place in place_wishes(&[step]) {
                let answer = WishAnswer::Placed(place_everything(dictation.board()));
                send(
                    &mut dictation,
                    now + 1,
                    &Command::Result {
                        wish: place.id,
                        answer,
                    },
                );
            }
        }
        let board = dictation.board();
        let person = match rng.below(4) {
            0 => board.items.iter().next().map(|item| Command::Edited {
                items: vec![item.id],
            }),
            1 => board
                .questions
                .keys()
                .next()
                .map(|question| Command::Answer {
                    question: *question,
                    reply: Reply::Choose(1),
                }),
            2 => Some(Command::Undo { part: None }),
            _ => None,
        };
        if let Some(command) = person {
            now += 10;
            let step = send(&mut dictation, now, &command);
            for place in place_wishes(&[step]) {
                let answer = WishAnswer::Placed(place_everything(dictation.board()));
                send(
                    &mut dictation,
                    now + 1,
                    &Command::Result {
                        wish: place.id,
                        answer,
                    },
                );
            }
        }
    }
    let stop = Command::Stop {
        next_part: PartNo(parts),
    };
    send(&mut dictation, now + 100, &stop);
    send(&mut dictation, now + 60_000, &Command::Tick);
    (dictation, steps)
}

// covers: REQ-SAME-001
#[test]
fn the_same_seeded_world_twice_gives_the_same_digest() {
    for seed in 1_000..1_150_u64 {
        let first = World::new(seed, 7).run();
        let second = World::new(seed, 0).run();
        assert_eq!(first, second, "seed {seed}: two runs differ");
    }
}

// covers: REQ-SAME-001
#[test]
fn the_same_commands_twice_give_the_same_steps_and_bytes() {
    for seed in 0..200_u64 {
        let (first, first_steps) = client_run(seed);
        let (second, second_steps) = client_run(seed);
        assert_eq!(
            first_steps.len(),
            second_steps.len(),
            "seed {seed}: step count"
        );
        for (index, (one, other)) in first_steps.iter().zip(&second_steps).enumerate() {
            assert!(one == other, "seed {seed}: step {index} differs");
        }
        assert!(
            first.events() == second.events(),
            "seed {seed}: events differ"
        );
        assert!(
            first.encoded().bytes() == second.encoded().bytes(),
            "seed {seed}: bytes differ"
        );
        assert!(
            first.durable() == second.durable(),
            "seed {seed}: states differ"
        );
    }
}

// covers: REQ-SAME-001
#[test]
fn different_seeds_give_different_events() {
    let digests: std::collections::BTreeSet<u64> = (0..50_u64)
        .map(|seed| client_run(seed).0.encoded().digest())
        .collect();
    assert!(
        digests.len() > 40,
        "the digest tells runs apart: {}",
        digests.len()
    );
}

/// The bytes of `ENCODING_VERSION` as the encoding writes it.
fn version_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut rest = u64::from(ENCODING_VERSION);
    loop {
        let low = (rest & 0x7f) as u8;
        rest >>= 7;
        if rest == 0 {
            bytes.push(low);
            return bytes;
        }
        bytes.push(low | 0x80);
    }
}

// covers: REQ-SAME-002
#[test]
fn every_encoding_starts_with_its_version() {
    assert_eq!(Encoder::new().bytes(), version_bytes().as_slice());
    for seed in 0..20_u64 {
        let (dictation, _) = client_run(seed);
        let bytes = dictation.encoded().bytes().to_vec();
        assert!(bytes.starts_with(&version_bytes()), "seed {seed}");
        let mut by_hand = Encoder::new();
        by_hand.list(dictation.events());
        assert_eq!(by_hand.bytes(), bytes.as_slice(), "seed {seed}: one form");
        assert_eq!(by_hand.digest(), fnv1a(&bytes));
    }
}

// covers: REQ-SAME-002
#[test]
fn equal_event_lists_encode_to_equal_bytes_and_unequal_ones_do_not() {
    for seed in 0..30_u64 {
        let (dictation, _) = client_run(seed);
        let events = dictation.events().to_vec();
        let copy = events.clone();
        let encode = |list: &[Event]| {
            let mut out = Encoder::new();
            out.list(list);
            out.bytes().to_vec()
        };
        assert_eq!(encode(&events), encode(&copy), "seed {seed}");
        let rebuilt = Dictation::rebuild(copy.clone(), TimeMs(0));
        if let Ok((rebuilt, _)) = rebuilt {
            let kept = &rebuilt.events()[..events.len()];
            assert_eq!(encode(kept), encode(&events), "seed {seed}: rebuilt prefix");
        }
        let mut moved = copy.clone();
        let last = moved.len() - 1;
        moved[last].at = TimeMs(moved[last].at.0 + 1);
        assert_ne!(
            encode(&moved),
            encode(&events),
            "seed {seed}: a moment counts"
        );
        let mut shorter = copy;
        shorter.pop();
        assert_ne!(
            encode(&shorter),
            encode(&events),
            "seed {seed}: the length counts"
        );
    }
}

// covers: REQ-SAME-002, REQ-SAME-004
#[test]
fn the_digest_is_fnv1a_with_fixed_values() {
    assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    let mut out = Encoder::new();
    out.u64(300);
    out.i64(-2);
    out.text("ab");
    out.bool(true);
    out.option::<PartNo>(None);
    let mut expected = version_bytes();
    expected.extend([0xac, 0x02, 3, 2, b'a', b'b', 1, 0]);
    assert_eq!(out.bytes(), expected.as_slice());
}

// covers: REQ-SAME-003
#[test]
fn seeded_worlds_rebuild_the_same_state_at_every_step() {
    let mut steps = 0;
    for seed in 0..150_u64 {
        steps += World::new(seed, 1).run().steps;
    }
    assert!(steps > 10_000, "enough steps were rebuilt: {steps}");
}

// covers: REQ-SAME-003
#[test]
fn seeded_clients_rebuild_the_same_state_after_every_step() {
    for seed in 0..60_u64 {
        let (dictation, steps) = client_run(seed);
        let events = dictation.events();
        let mut count = 0;
        for (index, step) in steps.iter().enumerate() {
            count += step.events.len();
            let prefix = &events[..count];
            let replayed = Durable::replay(prefix).unwrap();
            let again = Durable::replay(prefix).unwrap();
            assert!(
                replayed == again,
                "seed {seed}: replay is not the same twice"
            );
            if index + 1 == steps.len() {
                assert!(
                    &replayed == dictation.durable(),
                    "seed {seed}: the end state"
                );
            }
            if count == 0 || dictation.is_finished() && count == events.len() {
                continue;
            }
            let (rebuilt, step) = Dictation::rebuild(prefix.to_vec(), TimeMs(0)).unwrap();
            assert!(
                !matches!(step.answer, Answer::Fault(_)),
                "seed {seed}: rebuild after step {index}: {:?}",
                step.answer
            );
            assert!(
                rebuilt.board() == &replayed.board,
                "seed {seed}: the rebuilt board after step {index}"
            );
            assert_eq!(rebuilt.next_commit(), replayed.next_commit, "seed {seed}");
        }
        assert_eq!(
            count,
            events.len(),
            "seed {seed}: every event came in a step"
        );
    }
}

/// Digests of `World::new(seed, 0).run()` for seeds 0 to 20, computed once and fixed here. They
/// must come out the same on every system; a change of the encoding or of the core's decisions
/// changes them, and then they are computed again on purpose (and `ENCODING_VERSION` considered).
const GOLDEN: [u64; 21] = [
    0xd2a5_ce4c_50bb_bc73,
    0x775a_f66e_1b39_eb78,
    0x51a4_bcc2_c8ac_ccdf,
    0xff89_a63e_c269_cb8f,
    0xe5f9_3590_7979_84fe,
    0xffa6_40b5_8146_8455,
    0xe9d9_1381_f291_29f5,
    0x8771_3dc9_13bb_d75a,
    0x614a_6ef3_c6a8_4781,
    0x5b8e_23b2_ef31_583a,
    0xdeae_0781_edf5_fed3,
    0x5c75_23d8_9bbd_1100,
    0xa940_c458_01df_014c,
    0x8b1c_a5f1_cc13_bf11,
    0xc830_199e_8fa0_3ca8,
    0xea65_6ec9_a10b_3be5,
    0x0fc3_ed28_d54c_49bf,
    0xbca1_29f0_fd93_5e79,
    0xf428_2b67_7ab8_411b,
    0x49e9_4d06_b213_9dac,
    0x5ba0_33df_9189_a6b7,
];

// covers: REQ-SAME-004
#[test]
fn fixed_seeds_give_fixed_digests() {
    let found: Vec<u64> = (0..21_u64)
        .map(|seed| World::new(seed, 0).run().digest)
        .collect();
    let table: Vec<String> = found.iter().map(|d| format!("0x{d:016x},")).collect();
    assert!(
        found == GOLDEN,
        "the digests of seeds 0..=20 changed; they are now:\n{}",
        table.join("\n")
    );
}

// Deliberate break: in crates/shruti-core/src/model/event.rs, leave the moment out of an event's
// encoding:
//   sed -i 's/        self.at.encode(out);//' crates/shruti-core/src/model/event.rs
// Verified with encoding version 2: `fixed_seeds_give_fixed_digests` fails (seed 0 gives
// 0x5eef5577c7ab593c), and `equal_event_lists_encode_to_equal_bytes_and_unequal_ones_do_not`
// fails ("a moment counts").
