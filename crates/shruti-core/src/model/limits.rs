//! Limits of one dictation: raw as the host writes them, checked as a dictation uses them.

use crate::encoding::reader::{DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};
use crate::model::defaults::{self as default, Bound};
use crate::model::problem::SettingsProblem;

/// Limits as the host writes them. `Default` gives the values of `defaults`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LimitsDraft {
    /// Sound not yet heard that one dictation may hold.
    pub kept_sound_ms_max: u64,
    /// The longest part.
    pub part_ms_max: u64,
    /// Time for all hearings of one part.
    pub part_budget_ms: u64,
    /// How long missing frames or parts are waited for.
    pub part_wait_ms: u64,
    /// Sound before the first live words.
    pub live_first_ms: u64,
    /// New sound between two readings of live words.
    pub live_every_ms: u64,
    /// Time one reading of live words may take.
    pub live_budget_ms: u64,
    /// Time one placement may take.
    pub place_budget_ms: u64,
    /// Parts known and not yet committed.
    pub open_parts_max: u64,
    /// Hearings at the same time.
    pub parallel_hearings_max: u64,
    /// Parts in one dictation.
    pub parts_max: u64,
    /// Code points in one answer.
    pub answer_chars_max: u64,
    /// Words per second of sound.
    pub words_per_second_max: u64,
    /// Words allowed above the rate.
    pub words_extra_max: u64,
    /// Words in one part.
    pub part_words_max: u64,
    /// Times one run of words may follow itself in an answer.
    pub repeats_max: u64,
    /// Items placed at once.
    pub items_max: u64,
    /// Spans in one item.
    pub item_spans_max: u64,
    /// Questions in one dictation.
    pub questions_max: u64,
    /// Events in one dictation.
    pub events_max: u64,
    /// Gaps remembered in one part.
    pub part_gaps_max: u64,
    /// Length of one block of the sound store.
    pub sound_block_ms: u64,
}

impl Default for LimitsDraft {
    fn default() -> LimitsDraft {
        LimitsDraft {
            kept_sound_ms_max: default::KEPT_SOUND_MS_MAX.default,
            part_ms_max: default::PART_MS_MAX.default,
            part_budget_ms: default::PART_BUDGET_MS.default,
            part_wait_ms: default::PART_WAIT_MS.default,
            live_first_ms: default::LIVE_FIRST_MS.default,
            live_every_ms: default::LIVE_EVERY_MS.default,
            live_budget_ms: default::LIVE_BUDGET_MS.default,
            place_budget_ms: default::PLACE_BUDGET_MS.default,
            open_parts_max: default::OPEN_PARTS_MAX.default,
            parallel_hearings_max: default::PARALLEL_HEARINGS_MAX.default,
            parts_max: default::PARTS_MAX.default,
            answer_chars_max: default::ANSWER_CHARS_MAX.default,
            words_per_second_max: default::WORDS_PER_SECOND_MAX.default,
            words_extra_max: default::WORDS_EXTRA_MAX.default,
            part_words_max: default::PART_WORDS_MAX.default,
            repeats_max: default::REPEATS_MAX.default,
            items_max: default::ITEMS_MAX.default,
            item_spans_max: default::ITEM_SPANS_MAX.default,
            questions_max: default::QUESTIONS_MAX.default,
            events_max: default::EVENTS_MAX.default,
            part_gaps_max: default::PART_GAPS_MAX.default,
            sound_block_ms: default::SOUND_BLOCK_MS.default,
        }
    }
}

/// Limits that passed the check. Read them through `values`; they cannot change any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    values: LimitsDraft,
}

impl LimitsDraft {
    /// Events kept free for work already begun: an ending and a placement for every open part,
    /// every question, and the stop and finish. New parts and the person's commands are refused
    /// once the events left are no more than this, so the events never pass `events_max`.
    #[must_use]
    pub fn events_reserve(&self) -> u64 {
        let per_part = self.open_parts_max.saturating_mul(EVENTS_PER_OPEN_PART);
        per_part
            .saturating_add(self.questions_max)
            .saturating_add(EVENTS_TO_FINISH)
    }
}

/// Events an open part may still cause: its ending and one placement.
const EVENTS_PER_OPEN_PART: u64 = 2;
/// Events of the end: stopping and finished, and a rebuild with its placement.
const EVENTS_TO_FINISH: u64 = 4;

impl Limits {
    /// The checked values.
    #[must_use]
    pub fn values(&self) -> &LimitsDraft {
        &self.values
    }

    /// Checks every limit against its range and the limits against each other.
    pub(crate) fn check(draft: &LimitsDraft, problems: &mut Vec<SettingsProblem>) -> Limits {
        for (bound, value) in bounded_values(draft) {
            if !bound.allows(value) {
                problems.push(SettingsProblem::OutOfRange {
                    name: bound.name,
                    value,
                });
            }
        }
        if draft.part_ms_max.saturating_add(draft.sound_block_ms) > draft.kept_sound_ms_max {
            problems.push(SettingsProblem::Inconsistent {
                rule: "part_ms_max + sound_block_ms <= kept_sound_ms_max",
            });
        }
        if draft.sound_block_ms > draft.part_ms_max {
            problems.push(SettingsProblem::Inconsistent {
                rule: "sound_block_ms <= part_ms_max",
            });
        }
        if draft.events_max <= draft.events_reserve() {
            problems.push(SettingsProblem::Inconsistent {
                rule: "events_max > open_parts_max * 2 + questions_max + 4",
            });
        }
        Limits {
            values: draft.clone(),
        }
    }
}

/// Every limit beside its bound, so that one loop checks them all.
fn bounded_values(draft: &LimitsDraft) -> [(Bound, u64); 22] {
    [
        (default::KEPT_SOUND_MS_MAX, draft.kept_sound_ms_max),
        (default::PART_MS_MAX, draft.part_ms_max),
        (default::PART_BUDGET_MS, draft.part_budget_ms),
        (default::PART_WAIT_MS, draft.part_wait_ms),
        (default::LIVE_FIRST_MS, draft.live_first_ms),
        (default::LIVE_EVERY_MS, draft.live_every_ms),
        (default::LIVE_BUDGET_MS, draft.live_budget_ms),
        (default::PLACE_BUDGET_MS, draft.place_budget_ms),
        (default::OPEN_PARTS_MAX, draft.open_parts_max),
        (default::PARALLEL_HEARINGS_MAX, draft.parallel_hearings_max),
        (default::PARTS_MAX, draft.parts_max),
        (default::ANSWER_CHARS_MAX, draft.answer_chars_max),
        (default::WORDS_PER_SECOND_MAX, draft.words_per_second_max),
        (default::WORDS_EXTRA_MAX, draft.words_extra_max),
        (default::PART_WORDS_MAX, draft.part_words_max),
        (default::REPEATS_MAX, draft.repeats_max),
        (default::ITEMS_MAX, draft.items_max),
        (default::ITEM_SPANS_MAX, draft.item_spans_max),
        (default::QUESTIONS_MAX, draft.questions_max),
        (default::EVENTS_MAX, draft.events_max),
        (default::PART_GAPS_MAX, draft.part_gaps_max),
        (default::SOUND_BLOCK_MS, draft.sound_block_ms),
    ]
}

impl Encode for Limits {
    fn encode(&self, out: &mut Encoder) {
        for (_, value) in bounded_values(&self.values) {
            out.u64(value);
        }
    }
}

impl Limits {
    /// Reads limits as `encode` wrote them, in the order of `bounded_values`, without checking
    /// them: see `recheck`.
    pub(crate) fn decoded(input: &mut Decoder<'_>) -> Result<Limits, DecodeError> {
        let values = LimitsDraft {
            kept_sound_ms_max: input.u64()?,
            part_ms_max: input.u64()?,
            part_budget_ms: input.u64()?,
            part_wait_ms: input.u64()?,
            live_first_ms: input.u64()?,
            live_every_ms: input.u64()?,
            live_budget_ms: input.u64()?,
            place_budget_ms: input.u64()?,
            open_parts_max: input.u64()?,
            parallel_hearings_max: input.u64()?,
            parts_max: input.u64()?,
            answer_chars_max: input.u64()?,
            words_per_second_max: input.u64()?,
            words_extra_max: input.u64()?,
            part_words_max: input.u64()?,
            repeats_max: input.u64()?,
            items_max: input.u64()?,
            item_spans_max: input.u64()?,
            questions_max: input.u64()?,
            events_max: input.u64()?,
            part_gaps_max: input.u64()?,
            sound_block_ms: input.u64()?,
        };
        Ok(Limits { values })
    }

    /// Runs the check again on limits read back from bytes.
    pub(crate) fn recheck(&self, problems: &mut Vec<SettingsProblem>) {
        let _same = Limits::check(&self.values, problems);
    }
}
