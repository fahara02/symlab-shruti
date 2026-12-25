//! The contract suite passes a recogniser that keeps the contract and names the clauses broken by
//! one that does not.
#![cfg(feature = "contract")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    missing_docs,
    unused_results
)]

use shruti_core::{DurationMs, Permille, SampleRate, Spoken, TimeMs};
use shruti_hear::contract::{ContractInput, check};
use shruti_hear::fakes::{Scripted, ScriptedRecogniser};
use shruti_hear::{Clock, FakeClock, HearFailure, Heard, Recognise, Request};

fn input() -> ContractInput {
    ContractInput {
        expected: Some("no water seen".to_owned()),
        ..ContractInput::new(vec![300; 16_000], SampleRate(16_000), "en")
    }
}

#[test]
fn a_scripted_recogniser_keeps_the_contract() {
    let clock = FakeClock::at(TimeMs(0));
    let heard = Scripted::text("No water seen.").taking(DurationMs(200));
    let mut recogniser = ScriptedRecogniser::new(vec![heard]).on(&clock);
    assert_eq!(check(&mut recogniser, &clock, &input()), Ok(()));
}

/// Breaks every clause it can: hears empty clips, panics on odd words, never stops in time.
struct Careless {
    clock: FakeClock,
}

impl Recognise for Careless {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        if request.words.iter().any(|word| word.contains('\0')) {
            panic!("a NUL byte in a word");
        }
        self.clock.advance(DurationMs(request.budget.0 + 10_000));
        Ok(Heard {
            text: Spoken::new("something else".to_owned()),
            confidence: Permille::new(900),
        })
    }
}

#[test]
fn a_careless_recogniser_is_caught() {
    let clock = FakeClock::at(TimeMs(0));
    let mut careless = Careless {
        clock: clock.clone(),
    };
    let breaks = check(&mut careless, &clock, &input()).unwrap_err();
    let checks: Vec<&str> = breaks.iter().map(|found| found.check).collect();
    assert!(checks.contains(&"empty clip"));
    assert!(checks.contains(&"speech is heard"));
    assert!(checks.contains(&"odd words"));
    assert!(checks.contains(&"silence"));
    for found in &breaks {
        assert!(
            !found.detail.contains("something else"),
            "no heard text in a break"
        );
    }
    assert!(clock.now() > TimeMs(0));
}

/// Hears well, but gives word times that run backwards when keyed.
struct Backwards;

impl Recognise for Backwards {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        shruti_hear::refuse_empty(request)?;
        Ok(Heard {
            text: Spoken::new("no water seen".to_owned()),
            confidence: None,
        })
    }

    fn hear_keyed(
        &mut self,
        request: &Request<'_>,
        _request_key: u64,
    ) -> Result<shruti_hear::HeardTimed, HearFailure> {
        let heard = self.hear(request)?;
        let time = |start_ms, end_ms| shruti_core::WordTime { start_ms, end_ms };
        Ok(shruti_hear::HeardTimed {
            heard,
            times: vec![time(500, 600), time(100, 200), time(700, 800)],
            provisional: false,
        })
    }
}

// covers: REQ-HEAR-002
#[test]
fn the_keyed_hearing_is_checked_too() {
    let clock = FakeClock::at(TimeMs(0));
    let breaks = check(&mut Backwards, &clock, &input()).unwrap_err();
    assert_eq!(breaks.len(), 1, "{breaks:?}");
    assert_eq!(breaks[0].check, "keyed hearing");
}
