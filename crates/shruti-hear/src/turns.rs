//! Speaker turns a recogniser gives with its words, when it was asked to tell speakers apart
//! (its diarization, off unless a host sets it): runs of words with the recogniser's own label,
//! passed through as it gave them. A label means the same speaker only within one request.
//! Nothing here changes a word; the core never sees turns (the hub's edge reads them).

use shruti_core::Permille;

use crate::recognise::HeardTimed;

/// The longest speaker label a turn may carry, in bytes.
pub const TURN_LABEL_BYTES_MAX: usize = 64;

/// Words of one speaker in a row, as a recogniser labelled them.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SpeakerTurn {
    /// The first word's index in the heard text (words parted by spaces).
    pub from_word: u32,
    /// The last word's index, included.
    pub to_word: u32,
    /// The recogniser's label for the speaker (`speaker_0`, `1`): an id of its own, never text
    /// the person said.
    pub label: String,
    /// How sure the recogniser was, when it says.
    pub confidence: Option<Permille>,
}

impl SpeakerTurn {
    /// A turn, when `from_word <= to_word` and the label fits: 1 to 64 ASCII letters, digits,
    /// `-`, `_`, `.` or `:`.
    #[must_use]
    pub fn new(
        (from_word, to_word): (u32, u32),
        label: &str,
        confidence: Option<Permille>,
    ) -> Option<SpeakerTurn> {
        (from_word <= to_word && label_fits(label)).then(|| SpeakerTurn {
            from_word,
            to_word,
            label: label.to_owned(),
            confidence,
        })
    }
}

/// Whether a label fits: 1 to [`TURN_LABEL_BYTES_MAX`] ASCII letters, digits, `-`, `_`, `.`
/// or `:`.
#[must_use]
pub fn label_fits(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= TURN_LABEL_BYTES_MAX
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:".contains(&byte))
}

/// What a recogniser heard, with the speaker turns it gave (none unless it was asked).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Diarized {
    /// The text, times and confidence.
    pub timed: HeardTimed,
    /// The turns, by first word, never overlapping; empty when the recogniser gave none.
    pub turns: Vec<SpeakerTurn>,
}

impl Diarized {
    /// What was heard, with no turns.
    #[must_use]
    pub const fn new(timed: HeardTimed) -> Diarized {
        Diarized {
            timed,
            turns: Vec::new(),
        }
    }

    /// The same, with these turns when they fit its words ([`turns_fit`]), else with none.
    #[must_use]
    pub fn with_turns(mut self, turns: Vec<SpeakerTurn>) -> Diarized {
        let words = self.timed.heard.text.as_str().split_whitespace().count();
        self.turns = if turns_fit(&turns, words) {
            turns
        } else {
            Vec::new()
        };
        self
    }
}

/// Whether turns fit a text of `words` words: each inside it, in order, none overlapping.
#[must_use]
pub fn turns_fit(turns: &[SpeakerTurn], words: usize) -> bool {
    let inside = turns.iter().all(|turn| {
        turn.from_word <= turn.to_word
            && usize::try_from(turn.to_word).is_ok_and(|last| last < words)
    });
    let ordered = turns
        .windows(2)
        .all(|pair| matches!(pair, [one, next] if one.to_word < next.from_word));
    inside && ordered
}

/// The turns of words labelled one by one: words in a row with the same label become one turn,
/// its confidence the lowest of its words'. A word with no label, or a label that does not fit
/// ([`label_fits`]), is in no turn.
#[must_use]
pub fn turns_of_labels(labels: &[Option<(&str, Option<Permille>)>]) -> Vec<SpeakerTurn> {
    let mut turns: Vec<SpeakerTurn> = Vec::new();
    for (index, label) in labels.iter().enumerate() {
        let Ok(index) = u32::try_from(index) else {
            break;
        };
        let Some((label, confidence)) = label.filter(|(label, _)| label_fits(label)) else {
            continue;
        };
        match turns.last_mut() {
            Some(turn) if turn.label == label && turn.to_word.checked_add(1) == Some(index) => {
                turn.to_word = index;
                turn.confidence = lower(turn.confidence, confidence);
            }
            Some(_) | None => turns.extend(SpeakerTurn::new((index, index), label, confidence)),
        }
    }
    turns
}

/// The lower of two confidences; one alone when the other is unknown.
fn lower(one: Option<Permille>, other: Option<Permille>) -> Option<Permille> {
    match (one, other) {
        (Some(one), Some(other)) => Some(one.min(other)),
        (one, other) => one.or(other),
    }
}

#[cfg(test)]
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
mod tests {
    use super::*;
    use crate::recognise::Heard;
    use shruti_core::Spoken;

    fn heard(text: &str) -> HeardTimed {
        HeardTimed {
            heard: Heard {
                text: Spoken::new(text.to_owned()),
                confidence: None,
            },
            times: Vec::new(),
            provisional: false,
        }
    }

    // covers: REQ-SPEAKERS-001
    #[test]
    fn labelled_words_become_runs_and_bad_labels_none() {
        let sure = Permille::new(900);
        let less = Permille::new(600);
        let labels = [
            Some(("speaker_0", sure)),
            Some(("speaker_0", less)),
            Some(("speaker_1", None)),
            None,
            Some(("two words", None)),
            Some(("speaker_1", None)),
        ];
        let turns = turns_of_labels(&labels);
        let shown: Vec<(u32, u32, &str)> = turns
            .iter()
            .map(|turn| (turn.from_word, turn.to_word, turn.label.as_str()))
            .collect();
        assert_eq!(
            shown,
            vec![
                (0, 1, "speaker_0"),
                (2, 2, "speaker_1"),
                (5, 5, "speaker_1")
            ]
        );
        assert_eq!(turns[0].confidence, less, "the lowest of its words");
    }

    // covers: REQ-SPEAKERS-001
    #[test]
    fn turns_pass_only_when_they_fit_the_words() {
        let turns = vec![
            SpeakerTurn::new((0, 1), "A", None).unwrap(),
            SpeakerTurn::new((2, 2), "B", None).unwrap(),
        ];
        let kept = Diarized::new(heard("one two three")).with_turns(turns.clone());
        assert_eq!(kept.turns.len(), 2);
        let past = Diarized::new(heard("one two")).with_turns(turns);
        assert!(
            past.turns.is_empty(),
            "a turn past the last word drops them all"
        );
        let overlapping = vec![
            SpeakerTurn::new((0, 1), "A", None).unwrap(),
            SpeakerTurn::new((1, 2), "B", None).unwrap(),
        ];
        assert!(!turns_fit(&overlapping, 3));
        assert!(SpeakerTurn::new((2, 1), "A", None).is_none());
        assert!(SpeakerTurn::new((0, 0), "", None).is_none());
    }
}
