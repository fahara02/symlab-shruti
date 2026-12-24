//! The sound store of one dictation: the door that checks every frame, and the room its sound
//! lives in until the part is heard. A refused frame changes nothing (DESIGN.md, "Sound at the
//! door").

use std::sync::Arc;

use crate::base::clip::Clip;
use crate::base::units::{DurationMs, PartNo, SampleOffset, Samples, TimeMs};
use crate::model::command::Frame;
use crate::model::outcome::Refused;
use crate::model::phrase::Gap;
use crate::model::settings::Settings;
use crate::sound::part::PartSound;
use crate::sound::pool::BlockPool;
use crate::sound::write::{blocks_needed, write_frame};

/// What the door did with a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admitted {
    /// Taken.
    Taken,
    /// Every sample of it had arrived already.
    AlreadyHad,
    /// Not taken; nothing changed.
    Refused(Refused),
    /// The part reached its longest length; it should be cut at what arrived.
    AtLimit,
}

/// All sound of one dictation that is not heard yet.
#[derive(Clone, Debug)]
pub struct SoundStore {
    pool: BlockPool,
    parts: Vec<PartSound>,
    part_samples_max: Samples,
}

impl SoundStore {
    /// Reserves all room the settings allow, once.
    #[must_use]
    pub fn new(settings: &Settings) -> SoundStore {
        let limits = settings.limits();
        let rate = settings.sample_rate();
        let block_len = rate.samples_in(DurationMs(limits.sound_block_ms));
        let block_len = usize::try_from(block_len.0.max(1)).unwrap_or(1);
        let kept = rate.samples_in(DurationMs(limits.kept_sound_ms_max));
        let part_max = rate.samples_in(DurationMs(limits.part_ms_max));
        // Rounded down, so that the sound held never passes its limit; the settings check keeps
        // room for one part beside it.
        let whole_blocks = kept
            .0
            .checked_div(u64::try_from(block_len).unwrap_or(1))
            .unwrap_or(0);
        let block_count = u32::try_from(whole_blocks).unwrap_or(0);
        let part_blocks = usize::try_from(blocks_for(part_max.0, block_len)).unwrap_or(0);
        let ranges = usize::try_from(limits.part_gaps_max.saturating_add(1)).unwrap_or(1);
        let slots = usize::try_from(limits.open_parts_max).unwrap_or(1);
        SoundStore {
            pool: BlockPool::new(block_count, block_len),
            parts: (0..slots)
                .map(|_| PartSound::reserved(part_blocks, ranges))
                .collect(),
            part_samples_max: part_max,
        }
    }

    /// The slot of a part.
    #[must_use]
    pub fn get(&self, part: PartNo) -> Option<&PartSound> {
        self.parts.iter().find(|slot| slot.part == Some(part))
    }

    /// Records whether the host heard a voice in a part it holds.
    pub fn set_voiced(&mut self, part: PartNo, voiced: bool) {
        let slot = self.parts.iter_mut().find(|slot| slot.part == Some(part));
        if let Some(slot) = slot {
            slot.voiced = voiced;
        }
    }

    /// The number of slots: the most parts held at once.
    #[must_use]
    pub fn slot_count(&self) -> usize {
        self.parts.len()
    }

    /// The slots in use, in slot order. Allocates nothing.
    pub fn held(&self) -> impl Iterator<Item = &PartSound> {
        self.parts.iter().filter(|slot| slot.part.is_some())
    }

    /// Parts held now, lowest first.
    #[must_use]
    pub fn parts_held(&self) -> Vec<PartNo> {
        let mut held: Vec<PartNo> = self.parts.iter().filter_map(|slot| slot.part).collect();
        held.sort_unstable();
        held
    }

    /// Samples held for sound not heard yet.
    #[must_use]
    pub fn kept(&self) -> Samples {
        let in_use = self
            .pool
            .block_count()
            .saturating_sub(self.pool.free_count());
        let in_use = u64::try_from(in_use).unwrap_or(u64::MAX);
        let block_len = u64::try_from(self.pool.block_len()).unwrap_or(0);
        Samples(in_use.saturating_mul(block_len))
    }

    /// Checks a frame at the door and, when it passes, keeps its samples.
    pub fn admit(&mut self, frame: &Frame, keeps_sound: bool, now: TimeMs) -> Admitted {
        let verdict = self.judge(frame, keeps_sound);
        if verdict != Admitted::Taken {
            return verdict;
        }
        let Some(index) = self.slot_for(frame.part, (frame.part_start, now)) else {
            return Admitted::Refused(Refused::OverLimit {
                limit: "open_parts_max",
            });
        };
        let Some(slot) = self.parts.get_mut(index) else {
            return Admitted::Refused(Refused::OverLimit {
                limit: "open_parts_max",
            });
        };
        slot.last_frame_at = now;
        write_frame(&mut self.pool, slot, frame);
        Admitted::Taken
    }

    /// Decides about a frame without changing anything.
    fn judge(&self, frame: &Frame, keeps_sound: bool) -> Admitted {
        let empty = PartSound::reserved(0, 0);
        let slot = self.get(frame.part).unwrap_or(&empty);
        let count = u64::try_from(frame.pcm.len()).unwrap_or(u64::MAX);
        let end = frame.offset.0.saturating_add(count);
        if slot.part.is_some() && slot.start != frame.part_start {
            return Admitted::Refused(Refused::Conflict {
                rule: "one start per part",
            });
        }
        if slot.length.is_some_and(|length| end > length.0) {
            return Admitted::Refused(Refused::PastCut);
        }
        if end > self.part_samples_max.0 {
            // Only sound that continues the part reaches its longest length; a frame far ahead
            // is refused and changes nothing, so one wild offset cannot cut a live part.
            if frame.offset.0 <= slot.covered.end() {
                return Admitted::AtLimit;
            }
            return Admitted::Refused(Refused::OverLimit {
                limit: "part_ms_max",
            });
        }
        if count == 0 || slot.covered.holds(frame.offset.0, end) {
            return Admitted::AlreadyHad;
        }
        self.judge_room(slot, frame, (end, keeps_sound))
    }

    /// Decides whether the frame's samples have room, and whether a gap before it is allowed.
    fn judge_room(
        &self,
        slot: &PartSound,
        frame: &Frame,
        (end, keeps_sound): (u64, bool),
    ) -> Admitted {
        let expected = slot.covered.contiguous_end();
        if keeps_sound && frame.offset.0 > expected {
            return Admitted::Refused(Refused::Gap {
                expected: Samples(expected),
            });
        }
        if slot.part.is_some() && slot.covered.would_overflow(frame.offset.0, end) {
            return Admitted::Refused(Refused::OverLimit {
                limit: "part_gaps_max",
            });
        }
        if self.slot_for_view(frame.part).is_none() {
            return Admitted::Refused(Refused::OverLimit {
                limit: "open_parts_max",
            });
        }
        if blocks_needed(slot, frame, self.pool.block_len()) > self.pool.free_count() {
            return Admitted::Refused(Refused::OverLimit {
                limit: "kept_sound_ms_max",
            });
        }
        Admitted::Taken
    }

    /// Records the cut of a part. A second cut with the same length counts once.
    pub fn cut(&mut self, part: PartNo, start: SampleOffset, cut: (Samples, TimeMs)) -> Admitted {
        let (length, now) = cut;
        if let Some(slot) = self.get(part) {
            if slot.start != start {
                return Admitted::Refused(Refused::Conflict {
                    rule: "one start per part",
                });
            }
            match slot.length {
                Some(known) if known == length => return Admitted::AlreadyHad,
                Some(_) => {
                    return Admitted::Refused(Refused::Conflict {
                        rule: "one length per part",
                    });
                }
                None if slot.covered.end() > length.0 => {
                    return Admitted::Refused(Refused::Conflict {
                        rule: "cut after its sound",
                    });
                }
                None => {}
            }
        }
        if length > self.part_samples_max {
            return Admitted::Refused(Refused::OverLimit {
                limit: "part_ms_max",
            });
        }
        let Some(index) = self.slot_for(part, (start, now)) else {
            return Admitted::Refused(Refused::OverLimit {
                limit: "open_parts_max",
            });
        };
        if let Some(slot) = self.parts.get_mut(index) {
            slot.length = Some(length);
            slot.cut_at = Some(now);
        }
        Admitted::Taken
    }

    /// The part's sound up to `upto`, holes filled with silence. This allocates: it is the
    /// clip a recogniser receives.
    #[must_use]
    pub fn clip(&self, part: PartNo, upto: Samples) -> Clip {
        let Some(slot) = self.get(part) else {
            return Clip::default();
        };
        let length = usize::try_from(upto.0).unwrap_or(0);
        let block_len = self.pool.block_len();
        let mut samples: Vec<i16> = vec![0; length];
        for (index, block) in slot.blocks.iter().enumerate() {
            let first = index.saturating_mul(block_len);
            let Some(number) = block else { continue };
            let source = self.pool.block(*number);
            let take = source.len().min(length.saturating_sub(first));
            let target = samples.get_mut(first..first.saturating_add(take));
            if let (Some(into), Some(from)) = (target, source.get(..take)) {
                into.copy_from_slice(from);
            }
        }
        for (low, high) in slot.covered.holes(upto.0) {
            let range = usize::try_from(low).unwrap_or(0)..usize::try_from(high).unwrap_or(0);
            samples
                .get_mut(range)
                .into_iter()
                .for_each(|hole| hole.fill(0));
        }
        Clip::new(Arc::from(samples))
    }

    /// The gaps of a part up to `length`, on the dictation's clock.
    #[must_use]
    pub fn gaps(&self, part: PartNo, length: Samples) -> Vec<Gap> {
        let Some(slot) = self.get(part) else {
            return Vec::new();
        };
        let shift = |offset: u64| SampleOffset(slot.start.0.saturating_add(offset));
        let holes = slot.covered.holes(length.0);
        holes
            .into_iter()
            .map(|(low, high)| Gap {
                from: shift(low),
                to: shift(high),
            })
            .collect()
    }

    /// Gives the part's room back.
    pub fn release(&mut self, part: PartNo) {
        let Some(slot) = self.parts.iter_mut().find(|slot| slot.part == Some(part)) else {
            return;
        };
        for block in slot.blocks.iter_mut() {
            if let Some(number) = block.take() {
                self.pool.give_back(number);
            }
        }
        slot.part = None;
        slot.covered.clear();
        slot.length = None;
        slot.cut_at = None;
    }

    /// The slot of a part, opening a free one when the part is new.
    fn slot_for(&mut self, part: PartNo, (start, now): (SampleOffset, TimeMs)) -> Option<usize> {
        if let Some(index) = self.parts.iter().position(|slot| slot.part == Some(part)) {
            return Some(index);
        }
        let index = self.parts.iter().position(|slot| slot.part.is_none())?;
        self.parts.get_mut(index)?.open(part, start, now);
        Some(index)
    }

    /// The slot a part has or would get, without opening it.
    fn slot_for_view(&self, part: PartNo) -> Option<usize> {
        let held = self.parts.iter().position(|slot| slot.part == Some(part));
        held.or_else(|| self.parts.iter().position(|slot| slot.part.is_none()))
    }
}

/// Blocks needed for `samples`, rounded up.
fn blocks_for(samples: u64, block_len: usize) -> u32 {
    let block_len = u64::try_from(block_len).unwrap_or(1).max(1);
    let whole = samples.checked_div(block_len).unwrap_or(0);
    let partial = u64::from(samples.checked_rem(block_len).unwrap_or(0) > 0);
    u32::try_from(whole.saturating_add(partial)).unwrap_or(u32::MAX)
}
