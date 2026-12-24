//! The contract suite passes a recogniser that keeps the contract and names the clauses broken by
//! one that does not.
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
