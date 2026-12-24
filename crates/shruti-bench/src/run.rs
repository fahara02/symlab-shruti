//! The run: every entrant hears every clip of the languages it serves, one at a time, each
//! hearing timed on the clock it is given, and each answer scored against what was said.

use shruti_core::{DurationMs, SampleRate};
use shruti_hear::{Clock, Request};

use crate::entrants::Entrant;
use crate::manifest::{Bench, Clip};
use crate::report::{Hearing, Outcome, Report};
use crate::score::{score, score_lost};
use crate::wav::resample;

/// Runs the bench: each entrant in turn hears each clip it serves, in the manifest's order.
///
/// A clip at another rate than the entrant takes is changed to its rate first, outside the
/// time measured. A hearing that fails counts every word said as deleted, so a recogniser
/// that refuses is never better than one that hears; its failure is counted too.
///
/// ```
/// use shruti_bench::{Bench, Entrant, Manifest, manifest::Format, run};
/// use shruti_bench::wav::{Sound, write_wav};
/// use shruti_hear::{FakeClock, fakes::{Scripted, ScriptedRecogniser}};
/// let manifest = Manifest::parse(r#"
///     [[languages]]
///     code = "en"
///     decisive = ["not"]
///     [[clips]]
///     name = "valve"
///     sound = "valve.wav"
///     language = "en"
///     said = "the valve is not open"
/// "#, Format::Toml).expect("a manifest");
/// let wav = write_wav(&Sound { samples: vec![0; 16_000], rate_hz: 16_000 });
/// let bench = Bench::check(&manifest, &|_| Ok(wav.clone())).expect("a bench");
/// let fake = ScriptedRecogniser::new(vec![Scripted::text("the valve is open")]);
/// let mut entrants = [Entrant::new("fake", 1_000, Box::new(fake))];
/// let report = run(&bench, &mut entrants, &FakeClock::default());
/// assert_eq!(report.rows[0].counts.decisive_deletions, 1);
/// ```
#[must_use]
pub fn run(bench: &Bench, entrants: &mut [Entrant], clock: &dyn Clock) -> Report {
    let mut hearings = Vec::new();
    for entrant in entrants.iter_mut() {
        for clip in &bench.clips {
            if !entrant.serves(&clip.language) {
                continue;
            }
            hearings.extend(hear(bench, entrant, clip, clock));
        }
    }
    Report::from_hearings(hearings)
}

/// One entrant hears one clip; none when the clip's language is not in the bench, which a
/// checked bench never has.
fn hear(bench: &Bench, entrant: &mut Entrant, clip: &Clip, clock: &dyn Clock) -> Option<Hearing> {
    let language = bench.languages.get(&clip.language)?;
    let sound = resample(&clip.sound, entrant.rate_hz);
    let words = language.words();
    let request = Request {
        sound: &sound.samples,
        sample_rate: SampleRate(entrant.rate_hz),
        language: &clip.language,
        words: &words,
        budget: DurationMs(entrant.budget_ms),
    };
    let started = clock.now();
    let answer = entrant.recogniser.hear(&request);
    let took_ms = clock.now().0.saturating_sub(started.0);
    let (outcome, counts) = match answer {
        Ok(heard) => (
            Outcome::Heard,
            score(language, &clip.said, heard.text.as_str()),
        ),
        Err(failure) => (Outcome::Failed(failure), score_lost(language, &clip.said)),
    };
    let sound_ms = clip.sound.duration_ms();
    Some(Hearing {
        recogniser: entrant.name.clone(),
        clip: clip.name.clone(),
        language: clip.language.clone(),
        outcome,
        counts,
        sound_ms,
        took_ms,
        ms_per_second: took_ms.saturating_mul(1_000).checked_div(sound_ms),
    })
}
