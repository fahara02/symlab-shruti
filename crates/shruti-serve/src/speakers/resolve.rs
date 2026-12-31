//! One part's evidence through its dictation's Kantha resolver, as Kantha's
//! `docs/shruti-integration.md` describes: the part with the host's label as its role, the
//! recogniser's speaker turns (scoped to the part, each run of words turned into samples by the
//! phrase's word times), and the sidecar's turns and voice matches (scoped to the dictation).
//! Out come the part's main speaker and its runs of words; speaker numbers never change within
//! a dictation.

use kantha_core::{
    Diarization, Evidence, Label, Part, Permille as KanthaPermille, RawTurn, Resolver, ScopedTurns,
    Turn, WordSpan, attribute_parts, attribute_words,
};
use shruti_core::{PartNo, Permille};
use shruti_hear::SpeakerTurn;
use shruti_server::{Person, Speakers, WordTurn};

/// What is known of one committed part.
pub(super) struct PartEvidence<'a> {
    /// The part's number.
    pub part: u32,
    /// Its first sample on the dictation's clock.
    pub start: u64,
    /// Its samples.
    pub length: u64,
    /// The host's label for it, when it has one.
    pub role: Option<&'a str>,
    /// Each word's samples on the dictation's clock, when the phrase has word times.
    pub times: &'a [(u64, u64)],
    /// The recogniser's speaker turns, by word.
    pub provider: &'a [SpeakerTurn],
    /// The sidecar's answer, its samples counted from the part's first.
    pub clusters: Option<&'a Diarization>,
    /// The dictation's session with the sidecar.
    pub session: u64,
}

/// The part's speakers, or `None` when nothing says who spoke it.
pub(super) fn resolve(resolver: &mut Resolver, evidence: &PartEvidence<'_>) -> Option<Speakers> {
    let parts = [Part {
        number: evidence.part,
        start: evidence.start,
        length: evidence.length,
        role: evidence.role.and_then(Label::new),
    }];
    let turns = resolved(resolver, &parts, evidence)?;
    let speaker = attribute_parts(&turns, &parts)
        .first()
        .and_then(|attributed| attributed.speaker);
    let [part] = parts;
    let words: Vec<WordSpan> = evidence
        .times
        .iter()
        .map(|(from, to)| WordSpan {
            start: from.saturating_sub(evidence.start),
            end: to.saturating_sub(evidence.start),
        })
        .collect();
    let runs = attribute_words(&turns, &part, &words);
    if speaker.is_none() && runs.is_empty() {
        return None;
    }
    let word_turns = runs
        .iter()
        .map(|run| {
            let span = run_span(evidence.times, run.from_word, run.to_word);
            let confidence = span.and_then(|span| confidence_over(&turns, span));
            WordTurn::new((run.from_word, run.to_word), run.speaker.0, confidence)
        })
        .collect();
    Some(Speakers::new(
        PartNo(evidence.part),
        speaker.map(|speaker| speaker.0),
        word_turns,
        people(resolver),
    ))
}

/// The resolver's turns for the part's evidence: the recogniser's turns scoped to the part, the
/// sidecar's to the dictation.
fn resolved(
    resolver: &mut Resolver,
    parts: &[Part],
    evidence: &PartEvidence<'_>,
) -> Option<Vec<Turn>> {
    let provider = [ScopedTurns {
        scope: u64::from(evidence.part),
        turns: provider_turns(evidence.provider, evidence.times),
    }];
    let shifted = evidence
        .clusters
        .map(|found| shift(found, evidence.start))
        .unwrap_or_default();
    let clusters = [ScopedTurns {
        scope: evidence.session,
        turns: shifted.turns,
    }];
    let input = Evidence::new()
        .with_parts(parts)
        .with_provider(&provider)
        .with_clusters(&clusters)
        .with_matches(&shifted.matches);
    Some(resolver.resolve(&input).ok()?.turns)
}

/// What is known of every speaker of the dictation so far.
fn people(resolver: &Resolver) -> Vec<Person> {
    let shown = |label: Option<Label>| label.map(|label| label.as_str().to_owned());
    resolver
        .speakers()
        .into_iter()
        .map(|known| Person::new(known.id.0, shown(known.role), shown(known.enrolled)))
        .collect()
}

/// The recogniser's turns on the dictation's clock: each run of words from its first word's
/// first sample to its last word's end. Turns whose words have no times, or whose label is no
/// Kantha label, are left out.
fn provider_turns(turns: &[SpeakerTurn], times: &[(u64, u64)]) -> Vec<RawTurn> {
    turns
        .iter()
        .filter_map(|turn| {
            let (start, end) = run_span(times, turn.from_word, turn.to_word)?;
            Some(RawTurn {
                start,
                end,
                label: Label::new(&turn.label)?,
                confidence: turn
                    .confidence
                    .and_then(|sure| KanthaPermille::new(sure.get())),
            })
        })
        .collect()
}

/// The samples of words `from` to `to` (included): the first's start to the last's end.
fn run_span(times: &[(u64, u64)], from: u32, to: u32) -> Option<(u64, u64)> {
    let first = times.get(usize::try_from(from).ok()?)?;
    let last = times.get(usize::try_from(to).ok()?)?;
    (first.0 < last.1).then_some((first.0, last.1))
}

/// The sidecar's answer moved from the part's clock to the dictation's.
fn shift(found: &Diarization, start: u64) -> Diarization {
    let mut moved = found.clone();
    for turn in &mut moved.turns {
        turn.start = turn.start.saturating_add(start);
        turn.end = turn.end.saturating_add(start);
    }
    for matched in &mut moved.matches {
        matched.start = matched.start.saturating_add(start);
        matched.end = matched.end.saturating_add(start);
    }
    moved
}

/// The confidence of the resolved turn that covers most of `span`, when it has one.
fn confidence_over(turns: &[Turn], (start, end): (u64, u64)) -> Option<Permille> {
    turns
        .iter()
        .map(|turn| {
            let shared = turn.end.min(end).saturating_sub(turn.start.max(start));
            (shared, turn.confidence)
        })
        .filter(|(shared, _)| *shared > 0)
        .max_by_key(|(shared, _)| *shared)
        .and_then(|(_, confidence)| confidence)
        .and_then(|sure| Permille::new(sure.get()))
}

#[cfg(test)]
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
mod tests {
    use super::*;
    use kantha_core::MergeSettings;

    /// Four words at 16 kHz, a quarter of a second each, in a part from sample 32 000.
    const TIMES: [(u64, u64); 4] = [
        (32_000, 36_000),
        (36_000, 40_000),
        (40_000, 44_000),
        (44_000, 48_000),
    ];

    fn evidence<'a>(
        part: u32,
        role: Option<&'a str>,
        provider: &'a [SpeakerTurn],
        times: &'a [(u64, u64)],
    ) -> PartEvidence<'a> {
        PartEvidence {
            part,
            start: times.first().map_or(0, |time| time.0),
            length: 16_000,
            role,
            times,
            provider,
            clusters: None,
            session: 9,
        }
    }

    fn turn(from: u32, to: u32, label: &str) -> SpeakerTurn {
        SpeakerTurn::new((from, to), label, None).unwrap()
    }

    // covers: REQ-SPEAKERS-007
    #[test]
    fn recogniser_turns_become_runs_of_numbered_speakers() {
        let mut resolver = Resolver::new(MergeSettings::default());
        let provider = [turn(0, 1, "speaker_0"), turn(2, 3, "speaker_1")];
        let speakers = resolve(&mut resolver, &evidence(1, None, &provider, &TIMES)).unwrap();
        let runs: Vec<(u32, u32, u32)> = speakers
            .turns
            .iter()
            .map(|run| (run.from_word, run.to_word, run.speaker))
            .collect();
        assert_eq!(runs, vec![(0, 1, 1), (2, 3, 2)]);
        assert_eq!(speakers.speaker, Some(1), "a tie goes to the lower number");
        assert_eq!(speakers.people.len(), 2);
    }

    // covers: REQ-SPEAKERS-007
    #[test]
    fn the_hosts_label_wins_and_names_the_speaker_for_later_parts() {
        let mut resolver = Resolver::new(MergeSettings::default());
        let provider = [turn(0, 3, "speaker_0")];
        let first = resolve(
            &mut resolver,
            &evidence(1, Some("interviewer"), &provider, &TIMES),
        )
        .unwrap();
        assert_eq!(first.speaker, Some(1));
        assert_eq!(first.people[0].role.as_deref(), Some("interviewer"));
        // Without words or turns the label alone still says who spoke.
        let bare = resolve(&mut resolver, &evidence(2, Some("guest"), &[], &[])).unwrap();
        assert_eq!(bare.speaker, Some(2));
        assert!(bare.turns.is_empty());
        let roles: Vec<Option<&str>> = bare
            .people
            .iter()
            .map(|person| person.role.as_deref())
            .collect();
        assert_eq!(roles, vec![Some("interviewer"), Some("guest")]);
        // Nothing at all: no speakers.
        assert!(resolve(&mut resolver, &evidence(3, None, &[], &[])).is_none());
    }

    #[test]
    fn turns_without_times_or_with_bad_labels_are_left_out() {
        assert!(provider_turns(&[turn(0, 1, "a")], &[]).is_empty());
        assert_eq!(provider_turns(&[turn(0, 1, "a")], &TIMES).len(), 1);
        assert_eq!(run_span(&TIMES, 1, 2), Some((36_000, 44_000)));
        assert_eq!(run_span(&TIMES, 3, 9), None);
    }
}
